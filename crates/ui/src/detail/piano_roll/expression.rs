// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! MPE in the piano roll (#930, `docs/spec/ui-clip-editor.md` › MPE): each note's own pitch curve
//! over the grid, and the Slide, Pressure, Velocity and Release lanes below the notes.
//!
//! The selected notes' curves are edited where they are:
//! - a click on a line adds a point on it; a click on a point removes it; Shift and a click on a
//!   point selects it with others, and dragging a selected point moves them all;
//! - a point drags freely (Alt: on the grid and whole semitones), Shift keeps the drag to one
//!   axis and makes vertical moves fine, and a point dragged past a neighbour removes it;
//! - a vertical drag on a line or a bend's diamond curves the segment, Shift moves it;
//!   a double-click on a diamond or Alt and a double-click on a line straightens it;
//! - a double-click on the empty grid or lane in a selected note's time adds a point;
//! - with the Draw tool, a drag over a selected note's time draws the curve freehand;
//! - Ctrl and a vertical drag in a lane scales the selected notes' curves there;
//! - a right-click on a point edits its value from the keyboard or deletes it.
//!
//! Each edit is one command and one undo step (`note.setExpression`, `note.scaleExpression`,
//! `note.setReleaseVelocity`).

use std::borrow::Cow;
use std::collections::BTreeSet;

use egui::{Align2, Color32, Id, Pos2, Rangef, Rect, Sense, Shape, Stroke, Ui, Vec2};
use serde_json::{Value, json};
use suhina_engine::model::expression::{curve_value, shaped};
use suhina_engine::model::{ExpressionKind, ExpressionPoint, Lfo, MAX_CURVE_POINTS, Note, NoteId, NoteLfo};

use super::edits::Effect;
use super::{Layout, PianoClip, PianoRollState, Tool, nearest_line};
use crate::interaction::key_name::key_name;
use crate::interaction::timeline_grid::TimelineGrid;
use crate::kit::widgets::Action;

/// How far from a point or a line, in points, a press takes it.
const HANDLE: f32 = 5.0;
/// How far from the middle of a kept LFO's depth knob a press takes it.
const KNOB: f32 = 5.0;
/// The smallest gap kept between two points' offsets, in beats.
const GAP: f64 = 1.0e-4;
/// The drag, in points, that curves a segment all the way.
const CURVE_REACH: f32 = 80.0;
/// The fewest beats between two points a freehand stroke makes.
const DRAW_STEP: f64 = 1.0 / 64.0;
/// The height of the band at the top of the lanes that holds their toggles.
const HEADER: f32 = 12.0;

/// One of the lanes below the notes while MPE is on, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    Slide,
    Pressure,
    Velocity,
    Release,
}

impl Lane {
    pub(crate) const ALL: [Lane; 4] = [Lane::Slide, Lane::Pressure, Lane::Velocity, Lane::Release];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Lane::Slide => "Slide",
            Lane::Pressure => "Pressure",
            Lane::Velocity => "Velocity",
            Lane::Release => "Release",
        }
    }

    /// The curve the lane shows, for Slide and Pressure.
    pub(crate) fn kind(self) -> Option<ExpressionKind> {
        match self {
            Lane::Slide => Some(ExpressionKind::Timbre),
            Lane::Pressure => Some(ExpressionKind::Pressure),
            Lane::Velocity | Lane::Release => None,
        }
    }
}

/// How a point drag moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DragMode {
    /// One point, or the selected points together; `at`, where the grabbed point is in the curve
    /// as dragged: a hold point put before it moves it on by one, and each earlier point it
    /// passes, which goes, moves it back by one (› Editing points).
    Points { press: Pos2, at: Option<usize> },
    /// The segment after point `index`, up or down.
    Segment { press: Pos2 },
    /// The segment after point `index` curved, from the curvature it had.
    Curve { start_y: f32, start: f64 },
    /// A freehand stroke, the last offset it drew at.
    Draw { last: f64 },
}

/// A curve being edited by a drag: the note (by its id, so the drag stays on it when another
/// writer's edit moves it to another index), the curve as it is while dragged, the point or
/// segment it took, and the curve as it was when the drag began.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PointDrag {
    pub(crate) note: NoteId,
    pub(crate) kind: ExpressionKind,
    pub(crate) index: usize,
    pub(crate) curve: Vec<ExpressionPoint>,
    pub(crate) from: Vec<ExpressionPoint>,
    pub(crate) mode: DragMode,
}

impl PointDrag {
    /// Whether this drag is on note `id`'s `kind` curve.
    fn of(&self, id: Option<NoteId>, kind: ExpressionKind) -> bool {
        id == Some(self.note) && self.kind == kind
    }

    /// Where the point it took is in the curve as dragged.
    fn shown_index(&self) -> usize {
        match self.mode {
            DragMode::Points { at: Some(at), .. } => at,
            _ => self.index,
        }
    }
}

/// `moved` (the curve with point `grabbed` of `from` moved by `delta`) with a hold point put a
/// grid `step` before the grabbed point, at the value it had, when the grabbed point left a flat
/// stretch up or down: the bend then starts a step before the point, not at the point before it
/// (› Editing points). With the hold's index in the result and the grabbed point's. `None` when
/// the stretch before was not flat, the value did not change or there is no room for the hold.
pub(super) fn with_hold(
    from: &[ExpressionPoint],
    grabbed: usize,
    moved: &[ExpressionPoint],
    (delta, duration, step): (Move, f64, f64),
) -> Option<(Vec<ExpressionPoint>, usize)> {
    let old = from.get(grabbed)?;
    let before = from.get(grabbed.checked_sub(1)?)?;
    if (before.value - old.value).abs() > 1e-9 || !(step.is_finite() && step > 0.0) {
        return None;
    }
    let now = place_in(from, grabbed, moved, (delta.beats, duration))?;
    let offset = (old.offset + delta.beats).clamp(0.0, duration.max(0.0));
    let value = moved.get(now)?.value;
    if (value - old.value).abs() <= 1e-9 || moved.len() >= MAX_CURVE_POINTS {
        return None;
    }
    let hold = offset - step;
    let earlier = now.checked_sub(1).and_then(|i| moved.get(i)).map_or(f64::NEG_INFINITY, |p| p.offset);
    if hold <= earlier + GAP {
        return None;
    }
    let mut out = moved.to_vec();
    out.insert(now, ExpressionPoint::new(hold, old.value));
    Some((out, now + 1))
}

/// Where point `grabbed` of `from` is in `moved`, the curve with it moved by `beats` inside a note
/// `duration` long: the points it passed are gone, so its index can be another one.
fn place_in(
    from: &[ExpressionPoint],
    grabbed: usize,
    moved: &[ExpressionPoint],
    (beats, duration): (f64, f64),
) -> Option<usize> {
    let offset = (from.get(grabbed)?.offset + beats).clamp(0.0, duration.max(0.0));
    moved.iter().position(|p| (p.offset - offset).abs() <= GAP)
}

/// [`MpeState::point_span`] for `clip`: from the first selected point to the point after it, or
/// to the note's end when it is the last.
pub(super) fn point_span(clip: &PianoClip, state: &PianoRollState) -> Option<(ExpressionKind, f64, f64)> {
    let selection = &state.mpe.selection;
    let kind = selection.kind?;
    let note = clip.notes.position(selection.note?).and_then(|i| clip.notes.get(i))?;
    let curve = own_curve(note, kind);
    let first = *selection.points.first()?;
    let from = curve.get(first)?.offset;
    let to = curve.get(first + 1).map_or(note.duration, |p| p.offset);
    (to > from + GAP).then_some((kind, note.time + from, note.time + to))
}

/// Where the MPE LFO writes `kind`, in the clip's beats: the time selected, else the stretch
/// after the selected point of a `kind` curve, else nowhere in particular (the whole note).
pub(crate) fn lfo_span(state: &PianoRollState, kind: ExpressionKind) -> Option<(f64, f64)> {
    state
        .time_span()
        .filter(|(from, to)| to > from)
        .or_else(|| state.mpe.point_span.filter(|(of, _, _)| *of == kind).map(|(_, from, to)| (from, to)))
}

/// The selected points of one note's curve.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct PointSelection {
    pub(crate) note: Option<NoteId>,
    pub(crate) kind: Option<ExpressionKind>,
    pub(crate) points: BTreeSet<usize>,
}

/// A right-click on a point: its menu, and the value being typed after Edit value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PointMenu {
    pub(crate) note: NoteId,
    pub(crate) kind: ExpressionKind,
    pub(crate) point: usize,
    pub(crate) pos: Pos2,
    /// `Some` while the value is typed.
    pub(crate) text: Option<String>,
}

/// What the MPE editor keeps between frames besides the drag.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MpeState {
    /// Which lanes show, in [`Lane::ALL`]'s order.
    pub(crate) lanes: [bool; 4],
    /// The lanes as this frame lays them out.
    pub(crate) rects: Vec<(Lane, Rect)>,
    /// The band above the lanes that holds their toggles.
    pub(crate) header: Option<Rect>,
    pub(crate) selection: PointSelection,
    pub(crate) menu: Option<PointMenu>,
    /// A release-velocity drag: the notes and the value they take.
    pub(crate) release: Option<(Vec<usize>, f64)>,
    /// A Ctrl drag scaling a lane: its kind, where it started and the factor.
    pub(crate) scale: Option<(ExpressionKind, f32, f64)>,
    /// The key each bend ends on is named beside it.
    pub(crate) bend_targets: bool,
    /// The curve last edited, which Ctrl+A selects the points of.
    pub(crate) last_kind: ExpressionKind,
    /// The stretch from the first selected point to the next point (or the note's end), in the
    /// clip's beats, with its curve's kind: where the MPE LFO writes when no time is selected
    /// (› MPE LFO). Worked out each frame from the selection.
    pub(crate) point_span: Option<(ExpressionKind, f64, f64)>,
    /// The kept LFO picked (its note and its index among the note's LFOs): the clip panel's
    /// MPE LFO shows its settings and Apply updates it (› MPE LFO).
    pub(crate) kept: Option<(NoteId, usize)>,
    /// A kept LFO's stretch or depth being dragged.
    pub(crate) lfo_drag: Option<LfoDrag>,
    /// A right-click on a kept LFO: its menu, at the pointer.
    pub(crate) lfo_menu: Option<(NoteId, usize, Pos2)>,
}

/// Which part of a kept LFO's bar a drag took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LfoPart {
    /// The bar: the stretch moves.
    Body,
    Start,
    End,
    /// The knob in its middle: how far it swings.
    Depth,
}

/// A kept LFO being dragged: its note, which of its LFOs, the part, where the press was, and
/// the LFO as it was and as it is now.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LfoDrag {
    pub(crate) note: NoteId,
    pub(crate) index: usize,
    pub(crate) part: LfoPart,
    pub(crate) press: Pos2,
    pub(crate) from: NoteLfo,
    pub(crate) now: NoteLfo,
    /// Shift held: the depth moves ten times finer, in hundredths of a semitone.
    pub(crate) fine: bool,
}

impl Default for MpeState {
    fn default() -> Self {
        Self {
            lanes: [true, true, true, false],
            rects: Vec::new(),
            header: None,
            selection: PointSelection::default(),
            menu: None,
            release: None,
            scale: None,
            point_span: None,
            kept: None,
            lfo_drag: None,
            lfo_menu: None,
            bend_targets: true,
            last_kind: ExpressionKind::Pitch,
        }
    }
}

/// The height a lane starts at while MPE is on.
const LANE_START: f32 = 40.0;

/// The room below the notes MPE starts with: the header and [`LANE_START`] for each lane shown.
pub(super) fn lanes_height(state: &PianoRollState) -> f32 {
    HEADER + LANE_START * state.mpe.lanes.iter().filter(|on| **on).count().max(1) as f32
}

/// Splits `room`, the space below the notes, into the lanes shown while MPE is on, and returns
/// the velocity lane's part (empty at the room's foot when it is hidden). With MPE off the room
/// is the velocity lane's.
pub(super) fn split_lanes(state: &mut PianoRollState, room: Rect) -> Rect {
    state.mpe.rects.clear();
    state.mpe.header = None;
    if state.expression.is_none() {
        return room;
    }
    let header = Rect::from_min_max(room.min, Pos2::new(room.right(), (room.top() + HEADER).min(room.bottom())));
    state.mpe.header = Some(header);
    let shown: Vec<Lane> = Lane::ALL.iter().zip(state.mpe.lanes).filter(|(_, on)| *on).map(|(l, _)| *l).collect();
    let body = Rect::from_min_max(Pos2::new(room.left(), header.bottom()), room.max);
    let each = body.height() / shown.len().max(1) as f32;
    let mut velocity = Rect::from_min_max(room.left_bottom(), room.right_bottom());
    for (i, lane) in shown.iter().enumerate() {
        let top = body.top() + each * i as f32;
        let rect = Rect::from_min_max(Pos2::new(body.left(), top), Pos2::new(body.right(), top + each));
        if *lane == Lane::Velocity {
            velocity = rect;
        }
        state.mpe.rects.push((*lane, rect));
    }
    velocity
}

/// Where `kind`'s curve is drawn: pitch over the grid, slide and pressure in their lanes.
fn area_of(state: &PianoRollState, layout: &Layout, kind: ExpressionKind) -> Option<Rect> {
    match kind {
        ExpressionKind::Pitch => Some(layout.grid),
        _ => state.mpe.rects.iter().find(|(lane, _)| lane.kind() == Some(kind)).map(|(_, rect)| *rect),
    }
}

/// The y of the middle of a row `pitch` stands for, `pitch` a key and a fraction of a semitone
/// over it: between the rows of the keys either side of it, so folded rows bend to the rows
/// that are there. `None` when no key at or below and at or above it has a row.
pub(super) fn pitch_y(layout: &Layout, pitch: f64) -> Option<f32> {
    let pitch = pitch.clamp(0.0, 127.0);
    let middle = |key: u8| layout.rows.row_of(key).map(|_| layout.y_of(key) + layout.key_height / 2.0);
    let low = pitch.floor() as u8;
    let below = (0..=low).rev().find_map(|key| middle(key).map(|y| (f64::from(key), y)));
    let above = ((pitch.ceil() as u8)..=127).find_map(|key| middle(key).map(|y| (f64::from(key), y)));
    match (below, above) {
        (Some((k0, y0)), Some((k1, y1))) if k1 > k0 => Some(y0 + (y1 - y0) * ((pitch - k0) / (k1 - k0)) as f32),
        (Some((_, y)), _) | (None, Some((_, y))) => Some(y),
        (None, None) => None,
    }
}

/// The pitch, in keys and fractions of one, that a y stands for: the inverse of [`pitch_y`],
/// found among the rows shown.
pub(super) fn pitch_at(layout: &Layout, y: f32) -> Option<f64> {
    let mut rows: Vec<(f64, f32)> = (0..=127u8)
        .filter(|key| layout.rows.row_of(*key).is_some())
        .map(|key| (f64::from(key), layout.y_of(key) + layout.key_height / 2.0))
        .collect();
    rows.sort_by(|a, b| a.1.total_cmp(&b.1));
    let first = rows.first().copied()?;
    let last = rows.last().copied()?;
    if y <= first.1 {
        return Some(first.0 + f64::from((first.1 - y) / layout.key_height));
    }
    if y >= last.1 {
        return Some(last.0 - f64::from((y - last.1) / layout.key_height));
    }
    let at = rows.partition_point(|row| row.1 <= y);
    let (upper, lower) = (rows.get(at.checked_sub(1)?)?, rows.get(at)?);
    let t = f64::from((y - upper.1) / (lower.1 - upper.1).max(f32::EPSILON));
    Some(upper.0 + (lower.0 - upper.0) * t)
}

/// The height in a lane of a value from 0 to 1, 0 at its foot and 1 at its top.
pub(super) fn lane_y(lane: Rect, value: f64) -> f32 {
    lane.bottom() - 2.0 - (lane.height() - 4.0).max(0.0) * value.clamp(0.0, 1.0) as f32
}

/// The value, 0 to 1, at height `y` in a lane.
pub(super) fn lane_value(lane: Rect, y: f32) -> f64 {
    f64::from(((lane.bottom() - 2.0 - y) / (lane.height() - 4.0).max(1.0)).clamp(0.0, 1.0))
}

/// The screen y of `value` of `kind` for `note` in `area`.
fn y_of(layout: &Layout, note: &Note, kind: ExpressionKind, area: Rect, value: f64) -> Option<f32> {
    match kind {
        ExpressionKind::Pitch => pitch_y(layout, f64::from(note.key) + value),
        _ => Some(lane_y(area, value)),
    }
}

/// The value of `kind` a pointer at height `y` gives `note`: on whole semitones (pitch) or
/// whole MIDI steps (the lanes) when `snap`, exactly where the pointer is otherwise.
fn value_at(layout: &Layout, note: &Note, kind: ExpressionKind, area: Rect, y: f32, snap: bool) -> Option<f64> {
    let value = match kind {
        ExpressionKind::Pitch => {
            let value = pitch_at(layout, y)? - f64::from(note.key);
            if snap { value.round() } else { value }
        }
        _ => {
            let value = lane_value(area, y);
            if snap { (value * 127.0).round() / 127.0 } else { value }
        }
    };
    kind.clamp(value)
}

/// The beat at `x`, on the nearest grid line when `snap`.
fn beat_at(layout: &Layout, grid: TimelineGrid, x: f32, snap: bool) -> f64 {
    let beat = layout.beat_at(x);
    if snap { nearest_line(grid, beat) } else { beat }
}

/// A value as it is shown beside its point: a pitch in semitones, a lane value from 0 to 127.
pub(super) fn value_text(kind: ExpressionKind, value: f64) -> String {
    match kind {
        ExpressionKind::Pitch => format!("{value:+.2} st"),
        _ => format!("{:.0}", value * 127.0),
    }
}

/// Every point on the screen of a curve, by index.
fn handles(
    layout: &Layout,
    note: &Note,
    kind: ExpressionKind,
    area: Rect,
    curve: &[ExpressionPoint],
) -> Vec<(usize, Pos2)> {
    curve
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            y_of(layout, note, kind, area, p.value).map(|y| (i, Pos2::new(layout.x_of(note.time + p.offset), y)))
        })
        .collect()
}

/// The line a curve is drawn with: from the note's start at its first value, along its
/// segments (a curved one in steps), held to the note's end.
pub(super) fn curve_line(
    layout: &Layout,
    note: &Note,
    kind: ExpressionKind,
    area: Rect,
    curve: &[ExpressionPoint],
) -> Vec<Pos2> {
    let lfos = kept_of(note, kind);
    if !lfos.is_empty() {
        return lfo_line(layout, note, (kind, area), curve, &lfos);
    }
    let Some(first) = curve.first() else { return Vec::new() };
    let at = |offset: f64, value: f64| {
        y_of(layout, note, kind, area, value)
            .map(|y| Pos2::new(layout.x_of(note.time + offset.clamp(0.0, note.duration)), y))
    };
    let mut line = Vec::with_capacity(curve.len() + 2);
    line.extend(at(0.0, first.value));
    for (i, p) in curve.iter().enumerate() {
        line.extend(at(p.offset, p.value));
        if let Some(next) = curve.get(i + 1) {
            line.extend(arc_samples(p, next).filter_map(|(offset, value)| at(offset, value)));
        }
    }
    if let Some(last) = curve.last() {
        line.extend(at(note.duration, last.value));
    }
    line
}

/// The LFOs `note` keeps on its `kind` curve.
fn kept_of(note: &Note, kind: ExpressionKind) -> Vec<NoteLfo> {
    note.expression().map_or_else(Vec::new, |e| e.lfos.iter().filter(|l| l.kind == kind).copied().collect())
}

/// Whether `note` has a `kind` curve or an LFO riding on one: something to draw.
fn has_curve(note: &Note, kind: ExpressionKind) -> bool {
    note.expression().is_some_and(|e| !e.curve(kind).is_empty() || e.has_lfo(kind))
}

/// The fewest points one cycle of an LFO's wave is drawn across. Zoomed far out a faster wave
/// laid its swings over one another in a jagged block, and an outline of its range read as a
/// shape of its own; drawn slower, it reads as the same wave seen zoomed in.
const MIN_CYCLE: f32 = 24.0;

/// `lfo` as it is drawn at `layout`'s zoom: a cycle narrower than [`MIN_CYCLE`] (and than four
/// bent bands on the pitch curve) drawn that wide, with the same swing, envelope and delay.
fn shown_lfo(layout: &Layout, lfo: NoteLfo) -> NoteLfo {
    let per_beat = f64::from((layout.x_of(1.0) - layout.x_of(0.0)).abs());
    let fewest = if lfo.kind == ExpressionKind::Pitch && layout.bent {
        MIN_CYCLE.max(band_width(layout) * 4.0)
    } else {
        MIN_CYCLE
    };
    let cycle = lfo.lfo.period * per_beat;
    if !(per_beat > 0.0 && cycle.is_finite()) || cycle >= f64::from(fewest) {
        return lfo;
    }
    let period = f64::from(fewest) / per_beat;
    // a positive shift is a delay of that many cycles: kept as long in beats
    let shift = if lfo.lfo.shift > 0.0 { (lfo.lfo.shift * lfo.lfo.period / period).min(1.0) } else { lfo.lfo.shift };
    NoteLfo { lfo: Lfo { period, shift, ..lfo.lfo }, ..lfo }
}

/// The line of a curve `lfos` ride on: sampled every 2 points across the note, at most 4000
/// times, the curve's value with their swing, kept in the kind's range. A wave too fast to
/// follow at this zoom is drawn slower ([`shown_lfo`]).
fn lfo_line(
    layout: &Layout,
    note: &Note,
    (kind, area): (ExpressionKind, Rect),
    curve: &[ExpressionPoint],
    lfos: &[NoteLfo],
) -> Vec<Pos2> {
    let lfos: Vec<NoteLfo> = lfos.iter().map(|l| shown_lfo(layout, *l)).collect();
    let width = (layout.x_of(note.time + note.duration.max(0.0)) - layout.x_of(note.time)).abs();
    let steps = ((width / 2.0).ceil() as usize).clamp(1, 4000);
    (0..=steps)
        .filter_map(|i| {
            let offset = note.duration.max(0.0) * i as f64 / steps as f64;
            let base = curve_value(curve, offset).unwrap_or(kind.neutral());
            let swing: f64 = lfos.iter().map(|l| l.swing_at(offset)).sum();
            let value = kind.clamp(base + swing).unwrap_or(base);
            y_of(layout, note, kind, area, value).map(|y| Pos2::new(layout.x_of(note.time + offset), y))
        })
        .collect()
}

/// The middle a note's pitch LFOs swing around: its pitch curve without them (its row's middle
/// where it has no curve), drawn as a dashed line behind its wave. None when it keeps no pitch
/// LFO.
pub(super) fn center_line(layout: &Layout, note: &Note, curve: &[ExpressionPoint]) -> Option<Vec<Pos2>> {
    if kept_of(note, ExpressionKind::Pitch).is_empty() {
        return None;
    }
    let line = lfo_line(layout, note, (ExpressionKind::Pitch, layout.grid), curve, &[]);
    (line.len() > 1).then_some(line)
}

/// The color of [`center_line`] and of the key column's bend-end marks (`piano-pitch-center`),
/// and the halo around them (its `background-color`) that keeps them seen over a note.
pub(super) fn center_inks() -> (Color32, Color32) {
    let look = crate::kit::element::PIANO_PITCH_CENTER.look();
    (look.color(), look.background())
}

/// Draws [`center_line`]'s dashes `width` wide, each in its halo.
pub(super) fn draw_center(painter: &egui::Painter, line: &[Pos2], width: f32) {
    let (ink, halo) = center_inks();
    painter.extend(Shape::dashed_line(line, Stroke::new(width + 2.0, halo), 6.0, 4.0));
    painter.extend(Shape::dashed_line(line, Stroke::new(width, ink), 6.0, 4.0));
}

/// The selected notes the MPE layer edits and draws: a muted note has none of it (it plays
/// nothing for its expression to shape), so its curves, points and LFOs are neither drawn nor
/// edited.
pub(super) fn mpe_selected(clip: &PianoClip, state: &PianoRollState) -> Vec<usize> {
    state.selected.iter().copied().filter(|&i| clip.notes.get(i).is_some_and(|n| !n.muted)).collect()
}

/// Where the selected notes' bends end, as heights of the pitch they end at: the key column marks
/// each with a dot. A bend that ends back on its own key has none.
pub(super) fn bend_ends(layout: &Layout, clip: &PianoClip, state: &PianoRollState) -> Vec<f32> {
    mpe_selected(clip, state)
        .into_iter()
        .filter_map(|i| {
            let note = clip.notes.get(i)?;
            let curve = shown_curve(state, (i, clip.notes.id(i)), note, ExpressionKind::Pitch);
            let last = curve.last().filter(|p| p.value.abs() >= 0.5)?;
            pitch_y(layout, f64::from(note.key) + last.value)
        })
        .collect()
}

/// `note` as drawn: with a kept LFO being dragged as the drag leaves it.
pub(super) fn with_lfo_drag(state: &PianoRollState, id: Option<NoteId>, note: Note) -> Note {
    let Some(drag) = state.mpe.lfo_drag.as_ref().filter(|d| Some(d.note) == id) else { return note };
    let mut note = note;
    if let Some(slot) = note.expression_mut().lfos.get_mut(drag.index) {
        *slot = drag.now;
    }
    note
}

/// The points a segment is painted through between its ends. A straight one needs only its ends.
fn arc_samples(a: &ExpressionPoint, b: &ExpressionPoint) -> impl Iterator<Item = (f64, f64)> {
    let rise = b.value - a.value;
    let steps = if a.curve == 0.0 || rise == 0.0 { 1 } else { 16 };
    (1..steps).map(move |step| {
        let t = f64::from(step) / f64::from(steps);
        (a.offset + (b.offset - a.offset) * t, a.value + rise * shaped(t, a.curve, rise))
    })
}

/// The pitch line of a note's curve, for the tests and the hover.
#[cfg(test)]
pub(super) fn pitch_line(layout: &Layout, note: &Note, curve: &[ExpressionPoint]) -> Vec<Pos2> {
    curve_line(layout, note, ExpressionKind::Pitch, layout.grid, curve)
}

/// A note's own `kind` curve, empty when it has none.
fn own_curve(note: &Note, kind: ExpressionKind) -> &[ExpressionPoint] {
    note.expression().map_or(&[], |e| e.curve(kind))
}

/// The curve of `kind` a note shows: the one being dragged, a lane being scaled, or its own.
pub(super) fn shown_curve<'a>(
    state: &'a PianoRollState,
    (index, id): (usize, Option<NoteId>),
    note: &'a Note,
    kind: ExpressionKind,
) -> Cow<'a, [ExpressionPoint]> {
    match &state.expression_drag {
        Some(drag) if drag.of(id, kind) => Cow::Borrowed(&drag.curve),
        _ => match state.mpe.scale {
            Some((scaled, _, factor)) if scaled == kind && state.selected.contains(&index) => Cow::Owned(
                own_curve(note, kind)
                    .iter()
                    .map(|p| ExpressionPoint { value: (p.value * factor).clamp(0.0, 1.0), ..*p })
                    .collect(),
            ),
            _ => Cow::Borrowed(own_curve(note, kind)),
        },
    }
}

/// Lets go of a drag whose note is gone, or whose curve another writer changed since it began.
pub(super) fn settle_drag(clip: &PianoClip, state: &mut PianoRollState) {
    let Some(drag) = &state.expression_drag else { return };
    let current = clip.notes.position(drag.note).and_then(|i| clip.notes.get(i)).map(|n| own_curve(n, drag.kind));
    if current != Some(drag.from.as_slice()) {
        state.expression_drag = None;
    }
}

/// The colors the curves are drawn in: faint, near, selected, a selected point's ring, and the
/// edge under a selected line.
struct Inks {
    ink: Color32,
    bright: Color32,
    accent: Color32,
    edge: Color32,
}

fn inks(ui: &Ui) -> Inks {
    let ink = crate::kit::element::PIANO_NOTE.attribute("kind", "outline").look().color();
    let accent = crate::kit::element::PIANO_NOTE.attr(crate::kit::element::Attr::Selected, true).look().accent();
    let bright = ui.visuals().strong_text_color();
    let ink = if ink == Color32::TRANSPARENT { bright } else { ink };
    let accent = if accent == Color32::TRANSPARENT { ink } else { accent };
    // A selected note is drawn in the selection's color, so its curve takes the text's strong
    // color over an edge of the grid's own, which stands out on the note and on the grid alike.
    let edge = crate::kit::element::PIANO_GRID.look().background();
    let edge = if edge == Color32::TRANSPARENT { ui.visuals().extreme_bg_color } else { edge };
    Inks { ink, bright, accent, edge }
}

/// Draws the curves: pitch over the grid, the lanes below the notes with their toggles, the
/// selected notes' handles, the hovered or dragged point's value, and the point menu.
/// `preview` is the notes' drag in progress: what it moves is drawn where it puts it.
pub(super) fn draw(ui: &Ui, layout: &Layout, clip: &PianoClip, state: &PianoRollState, preview: Option<&Effect>) {
    let inks = inks(ui);
    let hover = ui.ctx().pointer_hover_pos();
    let notes: Vec<Note> = clip
        .notes
        .iter()
        .enumerate()
        .map(|(i, note)| super::drawing::shown_note(layout, state, preview, i, note))
        .collect();
    let curves = Curves { clip, notes: &notes, inks: &inks, hover };
    draw_curves(ui, layout, &curves, state, ExpressionKind::Pitch, layout.grid);
    for (lane, rect) in &state.mpe.rects {
        draw_lane_frame(ui, layout, *lane, *rect, &inks);
        match lane.kind() {
            Some(kind) => draw_curves(ui, layout, &curves, state, kind, *rect),
            None if *lane == Lane::Release => draw_release(ui, layout, &notes, state, *rect, &inks),
            None => {}
        }
    }
    draw_header(ui, layout, state, &inks);
    draw_lfo_preview(ui, layout, clip, state, &inks);
}

/// While the clip panel's MPE LFO is chosen and the pointer is away from the grid (at the tool's
/// settings), what Apply would write, dashed over the notes it acts on (the selected ones, else
/// every sounding note), within the time selected when there is one. Over the grid it is not
/// drawn: there it would be taken for the notes' own curves.
fn draw_lfo_preview(ui: &Ui, layout: &Layout, clip: &PianoClip, state: &PianoRollState, inks: &Inks) {
    use crate::detail::midi_tools::{ToolsTab, Transform};
    if !(state.tools_open && state.tools_tab == ToolsTab::Transform && state.transform == Transform::MpeLfo) {
        return;
    }
    if ui.ctx().pointer_hover_pos().is_some_and(|p| layout.grid.contains(p)) {
        return;
    }
    let (kind, lfo, mode) = state.tools.lfo(clip.bar_beats);
    let add = mode.rides();
    let Some(area) = area_of(state, layout, kind) else { return };
    let painter = ui.painter_at(area);
    let span = lfo_span(state, kind);
    for (index, note) in clip.notes.iter().enumerate() {
        if note.muted || !(state.selected.is_empty() || state.selected.contains(&index)) {
            continue;
        }
        if span.is_some_and(|(from, to)| from >= note.time + note.duration || to <= note.time) {
            continue;
        }
        let existing = own_curve(note, kind);
        let local = span.map(|(from, to)| (from - note.time, to - note.time));
        let written = lfo.written(kind, note.duration, existing, local, add);
        let line = curve_line(layout, note, kind, area, &written);
        painter.extend(Shape::dashed_line(&line, Stroke::new(1.25, inks.accent), 4.0, 3.0));
    }
}

#[allow(clippy::too_many_arguments)]
/// What [`draw_curves`] draws from: the clip, its notes where a drag puts them, the colors and
/// the pointer.
struct Curves<'a> {
    clip: &'a PianoClip,
    notes: &'a [Note],
    inks: &'a Inks,
    hover: Option<Pos2>,
}

fn draw_curves(
    ui: &Ui,
    layout: &Layout,
    curves: &Curves<'_>,
    state: &PianoRollState,
    kind: ExpressionKind,
    area: Rect,
) {
    if area.height() < 4.0 {
        return;
    }
    let Curves { clip, notes, inks, hover } = *curves;
    let painter = ui.painter_at(area);
    let font = crate::kit::theme::ui_font(crate::kit::theme::TEXT_SMALL);
    for (index, note) in notes.iter().enumerate() {
        if note.muted {
            continue;
        }
        let id = clip.notes.id(index);
        let dragged_lfo = with_lfo_drag(state, id, note.clone());
        let note = &dragged_lfo;
        let curve = shown_curve(state, (index, id), note, kind);
        if curve.is_empty() && !has_curve(note, kind) {
            continue;
        }
        let selected = state.selected.contains(&index);
        let line = curve_line(layout, note, kind, area, &curve);
        let dragged = state.expression_drag.as_ref().is_some_and(|d| d.of(id, kind));
        let near = dragged || hover.is_some_and(|p| near_line(layout, note, kind, &line, p));
        let color = if selected {
            inks.bright
        } else if near {
            inks.ink.gamma_multiply(0.8)
        } else {
            inks.ink.gamma_multiply(0.45)
        };
        // A bent note is its own line: the band drawn with the notes (› MPE › Bent notes).
        let bent = layout.bent && kind == ExpressionKind::Pitch;
        if selected && !bent {
            painter.add(Shape::line(line.clone(), Stroke::new(4.0, inks.edge.gamma_multiply(0.8))));
        }
        if !bent {
            painter.add(Shape::line(line, Stroke::new(if selected { 1.75 } else { 1.0 }, color)));
            // Its middle, dashed over it.
            if kind == ExpressionKind::Pitch
                && let Some(center) = center_line(layout, note, &curve)
            {
                draw_center(&painter, &center, 1.5);
            }
        }
        if kind == ExpressionKind::Pitch
            && state.mpe.bend_targets
            && let Some(last) = curve.last().filter(|last| last.value.abs() >= 0.5)
            && let Some(end) = pitch_y(layout, f64::from(note.key) + last.value)
        {
            let key = (f64::from(note.key) + last.value).round().clamp(0.0, 127.0) as u8;
            let x = layout.x_of(note.time + last.offset) + 3.0;
            painter.text(Pos2::new(x, end - 2.0), Align2::LEFT_BOTTOM, key_name(key), font.clone(), color);
        }
        if !selected {
            continue;
        }
        let chosen = |point: usize| {
            state.mpe.selection.note == id
                && state.mpe.selection.kind == Some(kind)
                && state.mpe.selection.points.contains(&point)
        };
        let active_point = state.expression_drag.as_ref().filter(|d| d.of(id, kind)).map(PointDrag::shown_index);
        if bent {
            // Each bend's own handle in its middle: dragged, it curves the bend.
            for (_, at) in bend_handles(layout, note, &curve) {
                let diamond = [Vec2::new(0.0, -4.5), Vec2::new(4.5, 0.0), Vec2::new(0.0, 4.5), Vec2::new(-4.5, 0.0)];
                painter.add(Shape::convex_polygon(
                    diamond.iter().map(|d| at + *d).collect(),
                    inks.edge,
                    Stroke::new(1.5, inks.accent),
                ));
            }
        }
        let points = handles(layout, note, kind, area, &curve);
        for (lfo, bar) in kept_bars(layout, note, kind, area) {
            let knob = knob_of(bar, &points);
            let picked = state.mpe.kept == id.map(|id| (id, lfo));
            let fill = if picked { inks.accent } else { inks.accent.gamma_multiply(0.55) };
            painter.rect_filled(bar, 2.0, fill);
            painter.rect_stroke(bar, 2.0, Stroke::new(1.0, inks.edge), egui::StrokeKind::Outside);
            painter.circle_filled(knob, 4.0, inks.edge);
            painter.circle_stroke(knob, 4.0, Stroke::new(1.5, inks.accent));
            if bar.width() > 30.0 {
                let font = crate::kit::theme::mono_font(crate::kit::theme::TEXT_TINY);
                painter.text(bar.left_center() + Vec2::new(3.0, 0.0), Align2::LEFT_CENTER, "LFO", font, inks.edge);
            }
        }
        let shown = sparse(points, hover, |p| chosen(p) || active_point == Some(p));
        for (point, at) in shown {
            painter.circle_filled(at, 4.5, inks.edge);
            painter.circle_stroke(at, 4.0, Stroke::new(1.5, inks.accent));
            painter.circle_filled(at, 3.0, if chosen(point) { inks.accent } else { color });
            let active = dragged && state.expression_drag.as_ref().is_some_and(|d| d.shown_index() == point);
            if (active || hover.is_some_and(|p| p.distance(at) <= HANDLE))
                && let Some(value) = curve.get(point).map(|p| p.value)
            {
                label(&painter, at, &value_text(kind, value), inks);
            }
        }
    }
}

/// A value beside a point, over a patch of the edge color.
fn label(painter: &egui::Painter, at: Pos2, text: &str, inks: &Inks) {
    let font = crate::kit::theme::mono_font(crate::kit::theme::TEXT_TINY);
    let galley = painter.layout_no_wrap(text.to_owned(), font, inks.bright);
    let rect = Rect::from_min_size(at + Vec2::new(8.0, -galley.size().y - 6.0), galley.size()).expand(2.0);
    painter.rect_filled(rect, 2.0, inks.edge);
    painter.galley(rect.min + Vec2::splat(2.0), galley, inks.bright);
}

/// A lane's background, its middle line and its name in the column at its left.
fn draw_lane_frame(ui: &Ui, layout: &Layout, lane: Lane, rect: Rect, inks: &Inks) {
    if lane == Lane::Velocity || rect.height() < 4.0 {
        return;
    }
    let painter = ui.painter_at(rect.union(column_of(layout, rect)));
    painter.rect_filled(rect, 0.0, crate::detail::detail_fill("panel"));
    painter.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, inks.ink.gamma_multiply(0.25)));
    painter.hline(rect.x_range(), lane_y(rect, 0.5).round() + 0.5, Stroke::new(1.0, inks.ink.gamma_multiply(0.12)));
    let column = column_of(layout, rect);
    painter.rect_filled(column, 0.0, crate::detail::detail_fill("panel"));
    if rect.height() >= 12.0 {
        let hint = crate::kit::element::LABEL.attribute("kind", "hint").look().color();
        let font = crate::kit::theme::mono_font(crate::kit::theme::TEXT_TINY);
        painter.text(column.left_top() + Vec2::new(3.0, 1.0), Align2::LEFT_TOP, lane.name(), font, hint);
    }
}

/// The column at the left of a lane, under the keys.
fn column_of(layout: &Layout, rect: Rect) -> Rect {
    Rect::from_min_max(Pos2::new(layout.strip.left(), rect.top()), Pos2::new(layout.keys.right(), rect.bottom()))
}

/// The release lane: a stem at each note's start as high as its release velocity.
fn draw_release(ui: &Ui, layout: &Layout, notes: &[Note], state: &PianoRollState, rect: Rect, inks: &Inks) {
    if rect.height() < 4.0 {
        return;
    }
    let painter = ui.painter_at(rect);
    for (index, note) in notes.iter().enumerate().filter(|(_, n)| !n.muted) {
        let selected = state.selected.contains(&index);
        let value = match &state.mpe.release {
            Some((notes, value)) if notes.contains(&index) => *value,
            _ => f64::from(note.release_velocity),
        };
        let x = layout.x_of(note.time).round() + 0.5;
        let top = lane_y(rect, value);
        let color = if selected { inks.bright } else { inks.ink.gamma_multiply(0.6) };
        painter.line_segment([Pos2::new(x, rect.bottom()), Pos2::new(x, top)], Stroke::new(2.0, color));
        painter.circle_filled(Pos2::new(x, top), 2.5, color);
    }
}

/// The toggles of the lanes, in the column at the top of the room below the notes.
fn draw_header(ui: &Ui, layout: &Layout, state: &PianoRollState, inks: &Inks) {
    let Some(header) = state.mpe.header else { return };
    let painter = ui.painter_at(header.union(column_of(layout, header)));
    painter.rect_filled(header.union(column_of(layout, header)), 0.0, crate::detail::detail_fill("panel"));
    let font = crate::kit::theme::mono_font(crate::kit::theme::TEXT_TINY);
    for (rect, (lane, on)) in toggle_rects(layout, header).into_iter().zip(Lane::ALL.iter().zip(state.mpe.lanes)) {
        if on {
            painter.rect_filled(rect, 2.0, inks.accent.gamma_multiply(0.6));
        }
        painter.rect_stroke(rect, 2.0, Stroke::new(1.0, inks.ink.gamma_multiply(0.5)), egui::StrokeKind::Inside);
        let letter = &lane.name()[..1];
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            letter,
            font.clone(),
            if on { inks.bright } else { inks.ink },
        );
    }
}

/// The four toggles' places, side by side in the column's part of the header.
fn toggle_rects(layout: &Layout, header: Rect) -> Vec<Rect> {
    let column = column_of(layout, header);
    let size = (column.width() / 4.0 - 2.0).clamp(6.0, header.height().max(6.0));
    (0..4)
        .map(|i| {
            Rect::from_min_size(
                Pos2::new(column.left() + 2.0 + i as f32 * (size + 2.0), header.top() + 1.0),
                Vec2::new(size, (header.height() - 2.0).max(4.0)),
            )
        })
        .collect()
}

/// The fewest points between two handles shown: a dense curve (an LFO's) shows its handles
/// thinned out, so they do not pile into a coil.
const HANDLE_SPACING: f32 = 9.0;

/// The handles worth showing: the first and last, those at least [`HANDLE_SPACING`] from the
/// last one kept, the one under the pointer, and those `keep` names (selected or dragged).
fn sparse(all: Vec<(usize, Pos2)>, hover: Option<Pos2>, keep: impl Fn(usize) -> bool) -> Vec<(usize, Pos2)> {
    let last = all.len().saturating_sub(1);
    let under = hover.and_then(|h| {
        all.iter()
            .filter(|(_, at)| at.distance(h) <= HANDLE)
            .min_by(|a, b| a.1.distance(h).total_cmp(&b.1.distance(h)))
            .map(|(i, _)| *i)
    });
    let mut out: Vec<(usize, Pos2)> = Vec::with_capacity(all.len());
    for (n, (i, at)) in all.iter().enumerate() {
        let spaced = out.last().is_none_or(|(_, kept)| kept.distance(*at) >= HANDLE_SPACING);
        if spaced || n == last || keep(*i) || under == Some(*i) {
            out.push((*i, *at));
        }
    }
    out
}

/// The middle of each bend of a bent note's pitch curve, by the index of the point it starts
/// from: the handle a drag curves it with (› MPE › Bent notes). A flat segment has none.
pub(super) fn bend_handles(layout: &Layout, note: &Note, curve: &[ExpressionPoint]) -> Vec<(usize, Pos2)> {
    curve
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[1].value != w[0].value)
        .filter_map(|(i, w)| {
            let middle = (w[0].offset + w[1].offset) / 2.0;
            let value = curve_value(curve, middle)?;
            let y = pitch_y(layout, f64::from(note.key) + value)?;
            Some((i, Pos2::new(layout.x_of(note.time + middle), y)))
        })
        .collect()
}

/// The bar of each LFO `note` keeps on its `kind` curve, by its index among the note's LFOs:
/// as long as its stretch, just above the curve there (pitch) or at the lane's top, or below the
/// curve (at the lane's bottom) while its amount is negative, so the side it is on is the way the
/// wave first swings. It is clear of the wave and of the curve's points alike: the points stay
/// where the curve is without the LFO, and one on the bar would take the presses on its knob. Bars
/// on one side whose stretches overlap stand in rows of their own, the later further out, so a note
/// keeping two LFOs on one stretch shows both.
pub(super) fn kept_bars(layout: &Layout, note: &Note, kind: ExpressionKind, area: Rect) -> Vec<(usize, Rect)> {
    let Some(expression) = note.expression() else { return Vec::new() };
    let (line, points) = if kind == ExpressionKind::Pitch {
        let curve = expression.curve(kind);
        (curve_line(layout, note, kind, area, curve), handles(layout, note, kind, area, curve))
    } else {
        (Vec::new(), Vec::new())
    };
    let lift = if layout.bent && kind == ExpressionKind::Pitch { band_width(layout) / 2.0 } else { 0.0 };
    let mut bars: Vec<(usize, Rect, bool)> = Vec::new();
    for (i, l) in expression.lfos.iter().enumerate().filter(|(_, l)| l.kind == kind) {
        let (left, right) = (layout.x_of(note.time + l.from), layout.x_of(note.time + l.to));
        let under = l.lfo.amount < 0.0;
        // How far out the wave's band and the points' handles reach over the stretch and its ends.
        let out = if under { 1.0 } else { -1.0 };
        let wave = line.iter().filter(|p| p.x >= left - 1.0 && p.x <= right + 1.0).map(|p| p.y + out * lift);
        let held = points.iter().map(|(_, p)| *p).filter(|p| p.x >= left - 2.0 * HANDLE && p.x <= right + 2.0 * HANDLE);
        let ys = wave.chain(held.map(|p| p.y + out * HANDLE));
        let edge = if under { ys.fold(f32::NEG_INFINITY, f32::max) } else { ys.fold(f32::INFINITY, f32::min) };
        let y = match (edge.is_finite(), under) {
            (true, false) => edge - 12.0,
            (true, true) => edge + 5.0,
            (false, false) => area.top() + 2.0,
            (false, true) => area.bottom() - 9.0,
        };
        let right = right.max(left + 4.0);
        // Out past every earlier bar on its side that it would overlap.
        let y = bars
            .iter()
            .filter(|(_, bar, side)| *side == under && bar.left() < right && bar.right() > left)
            .fold(y, |y, (_, bar, _)| if under { y.max(bar.top() + BAR_ROW) } else { y.min(bar.top() - BAR_ROW) });
        let y = y.clamp(area.top() + 1.0, (area.bottom() - 8.0).max(area.top() + 1.0));
        bars.push((i, Rect::from_min_max(Pos2::new(left, y), Pos2::new(right, y + 7.0)), under));
    }
    bars.into_iter().map(|(i, bar, _)| (i, bar)).collect()
}

/// How far apart two kept LFOs' bars stand when they share a stretch: a bar's height and a gap.
const BAR_ROW: f32 = 10.0;

/// Where the depth knob of a kept LFO's `bar` is: in its middle, or, with one of the curve's
/// `points` there, the nearest place along the bar clear of them. A lane's bar stays at the lane's
/// top and a pitch bar inside the grid, so neither can always be clear of the points itself.
fn knob_of(bar: Rect, points: &[(usize, Pos2)]) -> Pos2 {
    let middle = bar.center();
    let apart = KNOB + HANDLE;
    let on_bar = || points.iter().map(|(_, p)| *p).filter(|p| (p.y - middle.y).abs() < apart).map(|p| p.x);
    let clear = |x: f32| on_bar().all(|point| (x - point).abs() >= apart);
    if clear(middle.x) {
        return middle;
    }
    // Inside the grips at the bar's ends.
    let room = bar.x_range().shrink(KNOB + 3.0);
    on_bar()
        .flat_map(|x| [x - apart - 0.5, x + apart + 0.5])
        .filter(|x| room.contains(*x) && clear(*x))
        .min_by(|a, b| (a - middle.x).abs().total_cmp(&(b - middle.x).abs()))
        .map_or(middle, |x| Pos2::new(x, middle.y))
}

/// Whether `p` is over `note` or near its line.
fn near_line(layout: &Layout, note: &Note, kind: ExpressionKind, line: &[Pos2], p: Pos2) -> bool {
    (kind == ExpressionKind::Pitch && layout.note_rect(note).expand(HANDLE).contains(p))
        || line.windows(2).any(|w| distance_to_segment(p, w[0], w[1]) <= HANDLE * 1.5)
}

/// The widest a Medium bent note's band is drawn, in points: zoomed in on tall rows, a band its
/// share of the row would hide its bend and its LFO's wave under a block of colour. At 14 a
/// pitch LFO's wave still read as a heavy ribbon; 8 is what a Medium band is on ordinary rows.
const MAX_BAND: f32 = 8.0;

/// How wide a bent note's band is drawn: its share of the row (Settings › Clip editor › MPE ›
/// Bent note thickness), at most the row less the gap between rows, and at most [`MAX_BAND`]
/// scaled by that share against Medium's, so the thicknesses keep their order on tall rows.
pub(super) fn band_width(layout: &Layout) -> f32 {
    let share = layout.bent_width.clamp(0.1, 1.0);
    ((layout.key_height - 2.0) * share).min(MAX_BAND * share / 0.5).max(2.0)
}

/// The middle line of `note`'s band while pitch bends are drawn as bent notes and its curve is
/// `curve`; empty when they are not. With MPE on, a note without a pitch curve is a band too,
/// straight along the middle of its row, so the notes being shaped are all of one thickness; with
/// it off such a note fills its row, as notes do.
pub(super) fn band_line(layout: &Layout, note: &Note, curve: &[ExpressionPoint]) -> Vec<Pos2> {
    if !layout.bent {
        return Vec::new();
    }
    if curve.is_empty() && !has_curve(note, ExpressionKind::Pitch) {
        if !layout.straight_bands {
            return Vec::new();
        }
        let rect = layout.note_rect(note);
        return vec![rect.left_center(), rect.right_center()];
    }
    curve_line(layout, note, ExpressionKind::Pitch, layout.grid, curve)
}

/// Whether `pos` is on `note`'s band (› MPE › Bent notes): within half its width of the line,
/// in the note's time.
pub(super) fn on_band(layout: &Layout, note: &Note, pos: Pos2) -> bool {
    let line = band_line(layout, note, own_curve(note, ExpressionKind::Pitch));
    // A thin band is still easy to press: at least as near as a point's handle.
    let reach = (band_width(layout) / 2.0 + 0.5).max(HANDLE);
    let (start, end) = (layout.x_of(note.time), layout.x_of(note.time + note.duration.max(0.0)));
    pos.x >= start && pos.x <= end && line.windows(2).any(|w| distance_to_segment(pos, w[0], w[1]) <= reach)
}

/// How far `p` is from the segment `a`–`b`.
fn distance_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let length = ab.length_sq();
    let t = if length > 0.0 { ((p - a).dot(ab) / length).clamp(0.0, 1.0) } else { 0.0 };
    p.distance(a + ab * t)
}

/// Everything the widgets of one frame need.
struct Cx<'a> {
    ui: &'a Ui,
    layout: &'a Layout,
    clip: &'a PianoClip,
    grid: TimelineGrid,
    snap: bool,
    shift: bool,
    alt: bool,
    command: bool,
}

/// The MPE editor's widgets, made after the grid's and the lanes' so a press on a point, a line
/// or a lane's own gesture is theirs: the lane toggles, the lanes' backgrounds, the selected
/// notes' points and lines, the point menu. Returns whether one of them took the pointer.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_points(
    ui: &Ui,
    layout: &Layout,
    clip: &PianoClip,
    grid: TimelineGrid,
    snap: bool,
    state: &mut PianoRollState,
    actions: &mut Vec<Action>,
) -> bool {
    settle_drag(clip, state);
    let (shift, alt, command) =
        ui.input(|i| (i.modifiers.shift, i.modifiers.alt, i.modifiers.command || i.modifiers.ctrl));
    let cx = Cx { ui, layout, clip, grid, snap, shift, alt, command };
    let mut busy = header_toggles(&cx, state);
    busy |= lanes(&cx, state, actions);
    busy |= draw_strokes(&cx, state, actions);
    let selected = mpe_selected(clip, state);
    let kinds: Vec<ExpressionKind> = std::iter::once(ExpressionKind::Pitch)
        .chain(state.mpe.rects.iter().filter_map(|(lane, _)| lane.kind()))
        .collect();
    // One edit a frame: the first note that sends one ends the notes' turn. The menus and the
    // kept LFO's panel are still drawn that frame, or they would vanish for it and flash back.
    let mut edited = false;
    'kinds: for kind in kinds {
        let Some(area) = area_of(state, layout, kind) else { continue };
        for &index in &selected {
            if handle_note(&cx, (index, kind, area), state, actions, &mut busy) {
                edited = true;
                break 'kinds;
            }
        }
    }
    busy |= edited;
    busy |= point_menu(&cx, state, actions);
    busy |= lfo_menu(&cx, state, actions);
    busy |= kept_panel(&cx, state, actions);
    // A drag let go ends the frame after (its edit has reached the clip then); one whose widget
    // no frame made ends with the button.
    if state.mpe.lfo_drag.is_some() && !ui.input(|i| i.pointer.primary_down()) {
        let let_go = ui.ctx().data(|d| d.get_temp::<u64>(Id::unique(LFO_DRAG_LET_GO)));
        if let_go.is_none_or(|at| ui.ctx().cumulative_pass_nr() > at) {
            state.mpe.lfo_drag = None;
            ui.ctx().data_mut(|d| d.remove::<u64>(Id::unique(LFO_DRAG_LET_GO)));
        }
    }
    busy || state.expression_drag.is_some() || state.mpe.menu.is_some() || state.mpe.lfo_drag.is_some()
}

/// The lane toggles in the header.
fn header_toggles(cx: &Cx<'_>, state: &mut PianoRollState) -> bool {
    let Some(header) = state.mpe.header else { return false };
    let mut busy = false;
    for (i, rect) in toggle_rects(cx.layout, header).into_iter().enumerate() {
        let Some(lane) = Lane::ALL.get(i).copied() else { continue };
        let on = state.mpe.lanes.get(i).copied().unwrap_or(false);
        let response =
            crate::kit::widgets::button_area(cx.ui, rect, Id::unique(("piano-mpe-lane", lane.name())), lane.name());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, lane.name()));
        if response.hovered() {
            busy = true;
        }
        if response.clicked()
            && let Some(slot) = state.mpe.lanes.get_mut(i)
        {
            *slot = !on;
            state.expression_drag = None;
        }
        response.on_hover_text(format!("{} lane: show or hide", lane.name()));
    }
    busy
}

/// The lanes' own gestures: a double-click in a selected note's time adds a point; Ctrl and a
/// vertical drag scales the selected notes' curves; in the release lane, a drag on a stem sets
/// release velocity.
fn lanes(cx: &Cx<'_>, state: &mut PianoRollState, actions: &mut Vec<Action>) -> bool {
    let rects = state.mpe.rects.clone();
    let mut busy = false;
    for (lane, rect) in rects {
        if lane == Lane::Velocity || rect.height() < 4.0 {
            continue;
        }
        let response = cx.ui.interact(rect, Id::unique(("piano-mpe-lane-area", lane.name())), Sense::click_and_drag());
        let name = format!("{} lane", lane.name());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, &name));
        let pos = response.interact_pointer_pos().or_else(|| cx.ui.ctx().pointer_latest_pos());
        if response.hovered() || response.dragged() {
            busy = true;
        }
        if lane == Lane::Release {
            busy |= release_lane(cx, state, actions, &response, rect, pos);
            continue;
        }
        let Some(kind) = lane.kind() else { continue };
        if response.double_clicked()
            && let Some(pos) = pos
            && let Some(index) = lane_note(cx.layout, cx.clip, state, pos)
        {
            actions.extend(add_point(cx.layout, cx.clip, cx.grid, cx.snap, (index, kind, rect), pos));
            state.mpe.last_kind = kind;
        }
        if response.drag_started() && cx.command {
            let y = pos.map_or(rect.center().y, |p| p.y);
            state.mpe.scale = Some((kind, y, 1.0));
        }
        if response.dragged()
            && let Some(pos) = pos
            && let Some((scaled, start, factor)) = state.mpe.scale.as_mut()
            && *scaled == kind
        {
            *factor = 2f64.powf(f64::from((*start - pos.y) / (rect.height() * 0.5).max(8.0)));
        }
        if response.drag_stopped()
            && let Some((scaled, _, factor)) = state.mpe.scale
            && scaled == kind
            && (factor - 1.0).abs() > 1e-3
            && let sounding = mpe_selected(cx.clip, state)
            && !sounding.is_empty()
        {
            let mut params = cx.clip.address.clone();
            if let Some(map) = params.as_object_mut() {
                map.insert("notes".into(), json!(sounding));
                map.insert("kind".into(), json!(kind.name()));
                map.insert("factor".into(), json!(factor.clamp(0.0, 127.0)));
            }
            actions.push(Action::new("note.scaleExpression", params));
        }
    }
    busy
}

/// The release lane's drag: the stem nearest the press (within a few points of a note's start)
/// and, when that note is selected, every selected note take the height of the pointer.
fn release_lane(
    cx: &Cx<'_>,
    state: &mut PianoRollState,
    actions: &mut Vec<Action>,
    response: &egui::Response,
    rect: Rect,
    pos: Option<Pos2>,
) -> bool {
    if response.drag_started()
        && let Some(pos) = pos
        && let Some(index) = cx
            .clip
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| !n.muted && (cx.layout.x_of(n.time) - pos.x).abs() <= HANDLE)
            .min_by(|a, b| {
                let d = |n: &Note| (cx.layout.x_of(n.time) - pos.x).abs();
                d(a.1).total_cmp(&d(b.1))
            })
            .map(|(i, _)| i)
    {
        let notes = if state.selected.contains(&index) { mpe_selected(cx.clip, state) } else { vec![index] };
        state.mpe.release = Some((notes, lane_value(rect, pos.y)));
    }
    if response.dragged()
        && let Some(pos) = pos
        && let Some((_, value)) = state.mpe.release.as_mut()
    {
        *value = ((lane_value(rect, pos.y) * 127.0).round() / 127.0).max(1.0 / 127.0);
    }
    if response.drag_stopped()
        && let Some((notes, value)) = state.mpe.release.as_ref()
    {
        let mut params = cx.clip.address.clone();
        if let Some(map) = params.as_object_mut() {
            map.insert("notes".into(), json!(notes));
            map.insert("velocity".into(), json!((value * 127.0).round().clamp(1.0, 127.0)));
        }
        actions.push(Action::new("note.setReleaseVelocity", params));
        return true;
    }
    state.mpe.release.is_some()
}

/// With the Draw tool, a drag over a selected note's time draws its curve freehand: pitch over
/// the grid, slide or pressure in their lanes.
fn draw_strokes(cx: &Cx<'_>, state: &mut PianoRollState, actions: &mut Vec<Action>) -> bool {
    if state.tool != Tool::Draw {
        return false;
    }
    let mut busy = false;
    let kinds: Vec<ExpressionKind> = std::iter::once(ExpressionKind::Pitch)
        .chain(state.mpe.rects.iter().filter_map(|(lane, _)| lane.kind()))
        .collect();
    let selected = mpe_selected(cx.clip, state);
    for kind in kinds {
        let Some(area) = area_of(state, cx.layout, kind) else { continue };
        for &index in &selected {
            let Some(note) = cx.clip.notes.get(index) else { continue };
            let id = clip_id(cx.clip, index);
            let x0 = cx.layout.x_of(note.time).max(area.left());
            let x1 = cx.layout.x_of(note.time + note.duration).min(area.right());
            if x1 <= x0 {
                continue;
            }
            let rect = Rect::from_min_max(Pos2::new(x0, area.top()), Pos2::new(x1, area.bottom()));
            let response = cx.ui.interact(rect, Id::unique(("piano-mpe-draw", kind.name(), id)), Sense::drag());
            if response.hovered() || response.dragged() {
                cx.ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                busy = true;
            }
            let pos = cx.ui.ctx().pointer_latest_pos();
            if response.drag_started()
                && let Some(id) = id
            {
                let from = own_curve(note, kind).to_vec();
                state.expression_drag = Some(PointDrag {
                    note: id,
                    kind,
                    index: 0,
                    curve: from.clone(),
                    from,
                    mode: DragMode::Draw { last: f64::NAN },
                });
            }
            if response.dragged()
                && let Some(pos) = pos
                && let Some(drag) = state.expression_drag.as_mut().filter(|d| d.of(id, kind))
                && let DragMode::Draw { last } = &mut drag.mode
            {
                let offset = (beat_at(cx.layout, cx.grid, pos.x, cx.snap) - note.time).clamp(0.0, note.duration);
                if let Some(value) = value_at(cx.layout, note, kind, area, pos.y, cx.snap) {
                    *last = draw_point(&mut drag.curve, *last, offset, value);
                }
            }
            if response.drag_stopped()
                && let Some(drag) = state.expression_drag.as_ref().filter(|d| d.of(id, kind))
            {
                if drag.curve != drag.from {
                    actions.push(set_action(cx.clip, index, kind, &drag.curve));
                }
                state.mpe.last_kind = kind;
                return true;
            }
        }
    }
    busy
}

/// Puts a freehand point at `offset`: the points the stroke passed over since `last` go, and a
/// point closer than [`DRAW_STEP`] to the last one drawn takes its place. Returns the offset drawn
/// at.
pub(super) fn draw_point(curve: &mut Vec<ExpressionPoint>, last: f64, offset: f64, value: f64) -> f64 {
    if last.is_finite() {
        let (low, high) = if last <= offset { (last, offset) } else { (offset, last) };
        curve.retain(|p| !(p.offset > low + GAP && p.offset < high - GAP));
        if (offset - last).abs() < DRAW_STEP {
            // Too near the last one: it moves here instead.
            curve.retain(|p| (p.offset - last).abs() > GAP);
        }
    }
    curve.retain(|p| (p.offset - offset).abs() > GAP);
    if curve.len() >= MAX_CURVE_POINTS {
        return last;
    }
    let at = curve.partition_point(|p| p.offset < offset);
    curve.insert(at, ExpressionPoint::new(offset, value));
    if last.is_finite() { if (offset - last).abs() < DRAW_STEP { last } else { offset } } else { offset }
}

fn clip_id(clip: &PianoClip, index: usize) -> Option<NoteId> {
    clip.notes.id(index)
}

/// One selected note's points and lines of `kind` in `area`; true when an edit was sent.
fn handle_note(
    cx: &Cx<'_>,
    (index, kind, area): (usize, ExpressionKind, Rect),
    state: &mut PianoRollState,
    actions: &mut Vec<Action>,
    busy: &mut bool,
) -> bool {
    let Some(note) = cx.clip.notes.get(index) else { return false };
    let id = clip_id(cx.clip, index);
    let curve = shown_curve(state, (index, id), note, kind).into_owned();
    let hover = cx.ui.ctx().pointer_hover_pos();
    // The lines first, so a point at a line's end is the point's.
    let at = handles(cx.layout, note, kind, area, &curve);
    let bent = cx.layout.bent && kind == ExpressionKind::Pitch;
    // A bent note is pressed as a note along its band: its bends are curved by their handles.
    for (segment, middle) in if bent { bend_handles(cx.layout, note, &curve) } else { Vec::new() } {
        let active = state.expression_drag.as_ref().is_some_and(|d| {
            d.of(id, kind) && d.index == segment && matches!(d.mode, DragMode::Segment { .. } | DragMode::Curve { .. })
        });
        // egui picks the widget from the previous pass. Register the diamond before the press
        // and keep it through the first movement, even if that movement leaves the diamond.
        let rect = Rect::from_center_size(middle, Vec2::splat(HANDLE * 4.0)).intersect(area);
        if !active && !rect.is_positive() {
            continue;
        }
        let response = cx.ui.interact(rect, Id::unique(("piano-mpe-bend", id, segment)), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Bend curve"));
        if response.hovered() || response.dragged() || active {
            cx.ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            *busy = true;
        }
        if line_gestures(cx, (index, id, note, kind, area), segment, &curve, &response, state, actions) {
            return true;
        }
    }
    let drawn = with_lfo_drag(state, id, note.clone());
    // A quick drag can leave the line before egui reports drag_started.
    let target = cx.ui.input(|i| i.pointer.press_origin()).or(hover);
    let held = state
        .expression_drag
        .as_ref()
        .filter(|d| d.of(id, kind) && matches!(d.mode, DragMode::Segment { .. } | DragMode::Curve { .. }))
        .map(|d| d.index);
    // A wave is many samples: its line is worked out only with the pointer in the note's time.
    let time = Rangef::new(cx.layout.x_of(note.time), cx.layout.x_of(note.time + note.duration)).expand(HANDLE);
    let reached = held.is_some() || target.is_some_and(|p| area.contains(p) && time.contains(p.x));
    let segments = if bent || !reached { &[][..] } else { at.as_slice() };
    let lines = if segments.is_empty() { Vec::new() } else { pressed_lines(cx.layout, &drawn, (kind, area), &curve) };
    for &[(segment, a), (next, b)] in segments.array_windows() {
        if next != segment + 1 {
            continue;
        }
        let active = held == Some(segment);
        let pieces: Vec<[Pos2; 2]> = lines.iter().flat_map(|line| stretch(line, a, b)).collect();
        let rect = pieces.iter().flatten().fold(Rect::from_two_pos(a, b), |mut rect, p| {
            rect.extend_with(*p);
            rect
        });
        let rect = rect.expand(HANDLE).intersect(area);
        let near = target.is_some_and(|p| {
            rect.contains(p)
                && p.distance(a) > HANDLE
                && p.distance(b) > HANDLE
                && pieces.iter().any(|[from, to]| distance_to_segment(p, *from, *to) <= HANDLE)
        });
        if !active && !near {
            continue;
        }
        let response =
            cx.ui.interact(rect, Id::unique(("piano-mpe-line", kind.name(), id, segment)), Sense::click_and_drag());
        cx.ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        *busy = true;
        if line_gestures(cx, (index, id, note, kind, area), segment, &curve, &response, state, actions) {
            return true;
        }
    }
    // The kept LFOs' bars, before the points: a point over a bar is the point's.
    if let Some(id) = id {
        for (lfo, bar) in kept_bars(cx.layout, &drawn, kind, area) {
            let knob = knob_of(bar, &at);
            if lfo_bar(cx, (index, id, note, kind, area), (lfo, bar, knob), state, actions, busy) {
                return true;
            }
        }
    }
    let active = state.expression_drag.as_ref().filter(|d| d.of(id, kind));
    let active_point = active.map(PointDrag::shown_index);
    // The point being dragged: its index when it was grabbed, which names its widget.
    let grabbed = active.filter(|d| matches!(d.mode, DragMode::Points { .. })).map(|d| d.index);
    let selection = &state.mpe.selection;
    let chosen = |p: usize| selection.note == id && selection.kind == Some(kind) && selection.points.contains(&p);
    let shown = sparse(at, hover, |p| chosen(p) || active_point == Some(p));
    for (place, pos) in shown.iter().copied() {
        // A drag can change the dragged point's index (a neighbor it passed goes, a hold point
        // comes before it). Its widget keeps the index it was grabbed by, or egui would never
        // report the button let go; the other points, whose indices could then be the same, have
        // none until it is.
        let point = match grabbed {
            Some(grabbed) if active_point == Some(place) => grabbed,
            Some(_) => continue,
            None => place,
        };
        if !area.contains(pos) && grabbed.is_none() {
            continue;
        }
        let rect = point_rect(pos, &shown).intersect(area);
        let response =
            cx.ui.interact(rect, Id::unique(("piano-mpe-point", kind.name(), id, point)), Sense::click_and_drag());
        if response.hovered() || response.dragged() {
            cx.ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            *busy = true;
        }
        if point_gestures(cx, (index, id, note, kind, area), point, &curve, &response, state, actions) {
            return true;
        }
    }
    false
}

/// The lines `curve` is pressed on while it is drawn as one: the line as it is painted, which a
/// kept LFO swings off the curve, and the dashed middle of a pitch LFO's wave.
fn pressed_lines(
    layout: &Layout,
    note: &Note,
    (kind, area): (ExpressionKind, Rect),
    curve: &[ExpressionPoint],
) -> Vec<Vec<Pos2>> {
    let middle = (kind == ExpressionKind::Pitch).then(|| center_line(layout, note, curve)).flatten();
    std::iter::once(curve_line(layout, note, kind, area, curve)).chain(middle).collect()
}

/// The pieces of `line` between the points at `a` and `b`.
fn stretch(line: &[Pos2], a: Pos2, b: Pos2) -> impl Iterator<Item = [Pos2; 2]> {
    /// Less than a pixel: the same beat can round to another x.
    const SLACK: f32 = 0.01;
    line.array_windows().copied().filter(move |[from, to]| from.x >= a.x - SLACK && to.x <= b.x + SLACK)
}

/// Where a point handle at `pos` is pressed: a square [`HANDLE`] each way, but no further than
/// halfway to the nearest other handle in `shown`, so handles close together never overlap and a
/// press goes to the one nearest it, not to whichever was made last.
pub(super) fn point_rect(pos: Pos2, shown: &[(usize, Pos2)]) -> Rect {
    let nearest = shown
        .iter()
        .map(|(_, other)| (other.x - pos.x).abs().max((other.y - pos.y).abs()))
        .filter(|d| *d > 0.0)
        .fold(f32::INFINITY, f32::min);
    Rect::from_center_size(pos, Vec2::splat((HANDLE * 2.0).min(nearest)))
}

/// The shortest stretch a kept LFO is dragged to, in beats.
const MIN_KEPT: f64 = 1.0 / 64.0;

/// A kept LFO's bar: a click picks it (the clip panel shows its settings), a right-click opens its
/// menu, a drag of the bar moves its stretch, of an end moves that end, and of the knob in the
/// middle sets how far it swings. True when an edit was sent.
fn lfo_bar(
    cx: &Cx<'_>,
    (_, id, note, kind, area): (usize, NoteId, &Note, ExpressionKind, Rect),
    (lfo, bar, knob): (usize, Rect, Pos2),
    state: &mut PianoRollState,
    actions: &mut Vec<Action>,
    busy: &mut bool,
) -> bool {
    let Some(kept) = note.expression().and_then(|e| e.lfos.get(lfo)).copied() else { return false };
    let edge = |x: f32| Rect::from_min_max(Pos2::new(x - 3.0, bar.top() - 2.0), Pos2::new(x + 3.0, bar.bottom() + 2.0));
    let parts = [
        (LfoPart::Body, bar.expand2(Vec2::new(0.0, 3.0)), "LFO"),
        (LfoPart::Start, edge(bar.left()), "LFO start"),
        (LfoPart::End, edge(bar.right()), "LFO end"),
        (LfoPart::Depth, Rect::from_center_size(knob, Vec2::splat(2.0 * KNOB)), "LFO depth"),
    ];
    for (part, rect, label) in parts {
        let dragging = state.mpe.lfo_drag.as_ref().is_some_and(|d| d.note == id && d.index == lfo && d.part == part);
        let response =
            cx.ui.interact(rect, Id::unique(("piano-mpe-lfo", kind.name(), id, lfo, label)), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, label));
        if response.hovered() || dragging {
            *busy = true;
            cx.ui.ctx().set_cursor_icon(match part {
                LfoPart::Body => egui::CursorIcon::Grab,
                LfoPart::Start | LfoPart::End => egui::CursorIcon::ResizeHorizontal,
                LfoPart::Depth => egui::CursorIcon::ResizeVertical,
            });
        }
        if response.secondary_clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            state.mpe.lfo_menu = Some((id, lfo, pos));
            return false;
        }
        if response.clicked() || response.drag_started() {
            state.mpe.kept = Some((id, lfo));
        }
        // A double-click on its knob puts its depth back to what the MPE LFO tool starts with.
        if part == LfoPart::Depth && response.double_clicked() {
            let start = crate::detail::midi_tools::ToolSettings::default().lfo_amount;
            let amount = if kind == ExpressionKind::Pitch { start } else { start / 127.0 };
            if amount != kept.lfo.amount {
                let mut params = cx.clip.address.clone();
                params["note"] = json!({ "id": id.0 });
                params["lfo"] = json!(lfo);
                params["amount"] = json!(amount);
                actions.push(Action::new("note.setLfo", params));
                return true;
            }
        }
        let pos = cx.ui.ctx().pointer_latest_pos();
        if response.drag_started() {
            let press = cx.ui.input(|i| i.pointer.press_origin()).or(pos).unwrap_or_default();
            state.mpe.lfo_drag =
                Some(LfoDrag { note: id, index: lfo, part, press, from: kept, now: kept, fine: cx.shift });
        }
        if response.dragged()
            && let Some(pos) = pos
            && let Some(drag) = state.mpe.lfo_drag.as_mut().filter(|d| d.note == id && d.index == lfo && d.part == part)
        {
            // Shift pressed or let go mid-drag goes on from where the depth is, finer or not.
            if drag.part == LfoPart::Depth && drag.fine != cx.shift {
                (drag.press, drag.from, drag.fine) = (pos, drag.now, cx.shift);
            }
            drag.now = dragged_lfo(cx, (note, kind, area), drag, pos);
        }
        if response.drag_stopped()
            && let Some(drag) = state.mpe.lfo_drag.clone().filter(|d| d.note == id && d.index == lfo && d.part == part)
        {
            // Drawn as it was let go once more: the edit runs after this frame, so the clip has
            // it from the next one, and no frame between shows the LFO as it was before.
            let pass = cx.ui.ctx().cumulative_pass_nr();
            cx.ui.ctx().data_mut(|d| d.insert_temp(Id::unique(LFO_DRAG_LET_GO), pass));
            if drag.now != drag.from {
                let mut params = cx.clip.address.clone();
                params["note"] = json!({ "id": id.0 });
                params["lfo"] = json!(lfo);
                if (drag.now.from, drag.now.to) != (drag.from.from, drag.from.to) {
                    params["from"] = json!(note.time + drag.now.from);
                    params["to"] = json!(note.time + drag.now.to);
                }
                if drag.now.lfo.amount != drag.from.lfo.amount {
                    params["amount"] = json!(drag.now.lfo.amount);
                }
                actions.push(Action::new("note.setLfo", params));
            }
            return true;
        }
    }
    false
}

/// Where the frame a kept LFO's drag was let go in is kept: it is drawn as dragged until then.
const LFO_DRAG_LET_GO: &str = "piano-mpe-lfo-drag-let-go";

/// A kept LFO as `drag` leaves it with the pointer at `pos`: its stretch moved or an end of it,
/// on the grid unless Alt is held and kept inside the note; or how far it swings, by rows
/// (pitch, in steps of a twentieth of a semitone) or by the lane's height, ten times finer with
/// Shift (a hundredth of a semitone).
fn dragged_lfo(cx: &Cx<'_>, (note, kind, area): (&Note, ExpressionKind, Rect), drag: &LfoDrag, pos: Pos2) -> NoteLfo {
    let was = drag.from;
    let duration = note.duration.max(0.0);
    let by = beat_at(cx.layout, cx.grid, pos.x, cx.snap) - beat_at(cx.layout, cx.grid, drag.press.x, cx.snap);
    let fresh = |from: f64, to: f64| NoteLfo { from, to, lead: 0.0, tail: 0.0, ..was };
    match drag.part {
        LfoPart::Body => {
            let by = by.clamp(-was.from, duration - was.to);
            fresh(was.from + by, was.to + by)
        }
        LfoPart::Start => fresh((was.from + by).clamp(0.0, was.to - MIN_KEPT), was.to),
        LfoPart::End => fresh(was.from, (was.to + by).clamp(was.from + MIN_KEPT, duration)),
        LfoPart::Depth => {
            let (rate, steps) = if drag.fine { (0.1, 100.0) } else { (1.0, 20.0) };
            let up = f64::from(drag.press.y - pos.y) * rate;
            let amount = if kind == ExpressionKind::Pitch {
                let semitones = was.lfo.amount + up / f64::from(cx.layout.key_height.max(1.0));
                ((semitones * steps).round() / steps).clamp(-96.0, 96.0)
            } else {
                (was.lfo.amount + up / f64::from(area.height().max(1.0))).clamp(-1.0, 1.0)
            };
            NoteLfo { lfo: suhina_engine::model::Lfo { amount, ..was.lfo }, ..was }
        }
    }
}

/// A kept LFO's menu: Bake into points (every LFO the note keeps, `note.bakeLfo`) and Delete LFO.
fn lfo_menu(cx: &Cx<'_>, state: &mut PianoRollState, actions: &mut Vec<Action>) -> bool {
    let Some((note, lfo, pos)) = state.mpe.lfo_menu else { return false };
    let Some(index) = cx.clip.notes.position(note) else {
        state.mpe.lfo_menu = None;
        return false;
    };
    let mut picked: Option<&'static str> = None;
    let id = Id::unique("piano-mpe-lfo-menu");
    let area = crate::kit::floating::area(cx.ui.ctx(), id, crate::kit::floating::Kind::Popup)
        .order(egui::Order::Foreground)
        .fixed_pos(pos + Vec2::new(4.0, 4.0))
        .show(cx.ui.ctx(), |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_min_width(140.0);
                if crate::kit::menu::action(ui, "Bake into points", None, true).clicked() {
                    picked = Some("bake");
                }
                if crate::kit::menu::action(ui, "Delete LFO", None, true).clicked() {
                    picked = Some("delete");
                }
            });
        });
    let mut params = cx.clip.address.clone();
    match picked {
        Some("bake") => {
            params["notes"] = json!([index]);
            actions.push(Action::new("note.bakeLfo", params));
        }
        Some("delete") => {
            params["note"] = json!({ "id": note.0 });
            params["lfo"] = json!(lfo);
            actions.push(Action::new("note.removeLfo", params));
        }
        _ => {}
    }
    if picked.is_some() {
        state.mpe.kept = None;
    }
    let outside = cx.ui.input(|i| i.pointer.any_pressed())
        && cx.ui.ctx().pointer_latest_pos().is_some_and(|p| !area.response.rect.contains(p));
    if picked.is_some() || outside {
        state.mpe.lfo_menu = None;
    }
    true
}

/// The picked kept LFO's own panel over its bar (› MPE LFO › A kept LFO): its settings, each
/// change sent at once. True while the pointer is over it, so the grid under it takes nothing.
fn kept_panel(cx: &Cx<'_>, state: &mut PianoRollState, actions: &mut Vec<Action>) -> bool {
    let Some((id, lfo)) = state.mpe.kept else { return false };
    if state.mpe.lfo_menu.is_some() {
        return false;
    }
    let Some(note) = cx.clip.notes.position(id).and_then(|i| cx.clip.notes.get(i)) else { return false };
    let Some(kept) = note.expression().and_then(|e| e.lfos.get(lfo)).copied() else { return false };
    let drawn = with_lfo_drag(state, Some(id), note.clone());
    // While a note or a bar is dragged the panel lets the drag pass over it.
    let passive = state.gesture.is_some() || state.mpe.lfo_drag.is_some();
    // What a drag of its bar leaves it, so the fields follow the drag.
    let shown_lfo = drawn.expression().and_then(|e| e.lfos.get(lfo)).copied().unwrap_or(kept);
    let panel = crate::detail::detail_view::KeptPanel {
        address: &cx.clip.address,
        note: id,
        index: lfo,
        lfo: shown_lfo,
        note_rect: cx.layout.note_rect(note),
        room: cx.layout.grid,
        passive,
        bar_beats: cx.clip.bar_beats,
    };
    let shown = crate::detail::detail_view::kept_lfo_panel(cx.ui.ctx(), &panel, actions);
    if shown.closed {
        state.mpe.kept = None;
    }
    !passive && cx.ui.ctx().pointer_hover_pos().is_some_and(|p| shown.rect.contains(p))
}

/// Lets go of a picked kept LFO whose note is gone or no longer keeps it, or is not selected.
pub(super) fn settle_kept(clip: &PianoClip, state: &mut PianoRollState) {
    let Some((note, lfo)) = state.mpe.kept else { return };
    let index = clip.notes.position(note);
    let keeps = index.and_then(|i| clip.notes.get(i)).and_then(|n| n.expression()).is_some_and(|e| lfo < e.lfos.len());
    if !keeps || index.is_none_or(|i| !state.selected.contains(&i)) {
        state.mpe.kept = None;
    }
}

/// A line's click (a point on it), Shift drag (the segment moves), drag (it curves) and Alt
/// double-click (it straightens). True when an edit was sent.
fn line_gestures(
    cx: &Cx<'_>,
    (index, id, note, kind, area): (usize, Option<NoteId>, &Note, ExpressionKind, Rect),
    segment: usize,
    curve: &[ExpressionPoint],
    response: &egui::Response,
    state: &mut PianoRollState,
    actions: &mut Vec<Action>,
) -> bool {
    // A bent note's bend handle: a double-click alone straightens it, a click adds nothing.
    let bent = cx.layout.bent && kind == ExpressionKind::Pitch;
    if response.double_clicked() && (cx.alt || bent) {
        let mut edited = curve.to_vec();
        if let Some(p) = edited.get_mut(segment) {
            p.curve = 0.0;
        }
        actions.push(set_action(cx.clip, index, kind, &edited));
        state.mpe.last_kind = kind;
        return true;
    }
    if response.clicked()
        && !cx.alt
        && !cx.shift
        && !bent
        && let Some(pos) = response.interact_pointer_pos()
    {
        // A point on the line, at the value the line has there.
        let offset = (beat_at(cx.layout, cx.grid, pos.x, cx.snap) - note.time).clamp(0.0, note.duration);
        let Some(value) = curve_value(curve, offset) else { return false };
        let mut edited = curve.to_vec();
        let at = edited.partition_point(|p| p.offset < offset);
        if edited.get(at).is_some_and(|p| (p.offset - offset).abs() <= GAP) || edited.len() >= MAX_CURVE_POINTS {
            return false;
        }
        // The new point keeps the segment's shape on both sides.
        let shape = edited.get(at.wrapping_sub(1)).map_or(0.0, |p| p.curve);
        edited.insert(at, ExpressionPoint::curved(offset, value, shape));
        actions.push(set_action(cx.clip, index, kind, &edited));
        state.mpe.last_kind = kind;
        return true;
    }
    let pos = cx.ui.ctx().pointer_latest_pos();
    if response.drag_started()
        && let Some(id) = id
    {
        // A drag on a line bends it, as an automation segment's does; with Shift it moves.
        let press = cx.ui.input(|i| i.pointer.press_origin()).or(pos).unwrap_or_default();
        let mode = if cx.shift {
            DragMode::Segment { press }
        } else {
            DragMode::Curve { start_y: press.y, start: curve.get(segment).map_or(0.0, |p| p.curve) }
        };
        let from = own_curve(note, kind).to_vec();
        state.expression_drag = Some(PointDrag { note: id, kind, index: segment, curve: curve.to_vec(), from, mode });
    }
    if response.dragged()
        && let Some(pos) = pos
        && let Some(drag) = state.expression_drag.as_mut().filter(|d| d.of(id, kind) && d.index == segment)
    {
        let base = drag.from.clone();
        match drag.mode {
            DragMode::Curve { start_y, start } => {
                let amount = (start + f64::from((start_y - pos.y) / CURVE_REACH)).clamp(-1.0, 1.0);
                drag.curve = base;
                if let Some(p) = drag.curve.get_mut(segment) {
                    p.curve = if amount.abs() < 0.02 { 0.0 } else { amount };
                }
            }
            DragMode::Segment { press } => {
                let (Some(now), Some(then)) = (
                    value_at(cx.layout, note, kind, area, pos.y, false),
                    value_at(cx.layout, note, kind, area, press.y, false),
                ) else {
                    return false;
                };
                let by = if cx.snap && kind == ExpressionKind::Pitch { (now - then).round() } else { now - then };
                drag.curve = base;
                for i in [segment, segment + 1] {
                    if let Some(p) = drag.curve.get_mut(i) {
                        p.value = kind.clamp(p.value + by).unwrap_or(p.value);
                    }
                }
            }
            DragMode::Points { .. } | DragMode::Draw { .. } => {}
        }
    }
    if response.drag_stopped()
        && let Some(drag) = state.expression_drag.as_ref().filter(|d| d.of(id, kind) && d.index == segment)
    {
        if drag.curve != drag.from {
            actions.push(set_action(cx.clip, index, kind, &drag.curve));
        }
        state.mpe.last_kind = kind;
        return true;
    }
    false
}

/// A point's click (removes it, or with Shift selects it), right-click (its menu) and drag (it,
/// or the selected points, move). True when an edit was sent.
fn point_gestures(
    cx: &Cx<'_>,
    (index, id, note, kind, area): (usize, Option<NoteId>, &Note, ExpressionKind, Rect),
    point: usize,
    curve: &[ExpressionPoint],
    response: &egui::Response,
    state: &mut PianoRollState,
    actions: &mut Vec<Action>,
) -> bool {
    if response.secondary_clicked()
        && let (Some(id), Some(pos)) = (id, response.interact_pointer_pos())
    {
        state.mpe.menu = Some(PointMenu { note: id, kind, point, pos, text: None });
        return false;
    }
    if response.clicked() {
        state.mpe.last_kind = kind;
        if cx.shift {
            let selection = &mut state.mpe.selection;
            if selection.note != id || selection.kind != Some(kind) {
                *selection = PointSelection { note: id, kind: Some(kind), points: BTreeSet::new() };
            }
            if !selection.points.remove(&point) {
                selection.points.insert(point);
            }
            return false;
        }
        actions.push(set_action(cx.clip, index, kind, &removed(curve, point)));
        state.mpe.selection = PointSelection::default();
        return true;
    }
    let pos = cx.ui.ctx().pointer_latest_pos();
    if response.drag_started()
        && let Some(id) = id
    {
        let press = cx.ui.input(|i| i.pointer.press_origin()).or(pos).unwrap_or_default();
        // A point outside the selection drags alone and clears it.
        let selection = &state.mpe.selection;
        if !(selection.note == Some(id) && selection.kind == Some(kind) && selection.points.contains(&point)) {
            state.mpe.selection = PointSelection::default();
        }
        let from = own_curve(note, kind).to_vec();
        state.expression_drag = Some(PointDrag {
            note: id,
            kind,
            index: point,
            curve: curve.to_vec(),
            from,
            mode: DragMode::Points { press, at: None },
        });
    }
    if response.dragged()
        && let Some(pos) = pos
        && let Some(drag) = state.expression_drag.as_mut().filter(|d| d.of(id, kind) && d.index == point)
        && let DragMode::Points { press, .. } = drag.mode
    {
        let group: BTreeSet<usize> = if state.mpe.selection.points.is_empty() {
            BTreeSet::from([point])
        } else {
            state.mpe.selection.points.clone()
        };
        let moved = Move {
            beats: beat_at(cx.layout, cx.grid, pos.x, cx.snap) - beat_at(cx.layout, cx.grid, press.x, cx.snap),
            value: (|| {
                let now = value_at(cx.layout, note, kind, area, pos.y, false)?;
                let then = value_at(cx.layout, note, kind, area, press.y, false)?;
                Some(now - then)
            })()
            .unwrap_or(0.0),
        };
        let delta = constrain(moved, pos - press, cx.shift);
        drag.curve = moved_points(&drag.from, &group, point, delta, note.duration, kind, cx.snap);
        // One point taken off a flat stretch bends from a grid step before it; Alt (no snap)
        // keeps the slope from the point before (› Editing points).
        let held = (group.len() == 1 && cx.snap)
            .then(|| with_hold(&drag.from, point, &drag.curve, (delta, note.duration, cx.grid.step)))
            .flatten();
        let at = match held {
            Some((curve, at)) => {
                drag.curve = curve;
                Some(at)
            }
            None => place_in(&drag.from, point, &drag.curve, (delta.beats, note.duration)),
        };
        drag.mode = DragMode::Points { press, at };
    }
    if response.drag_stopped()
        && let Some(drag) = state.expression_drag.as_ref().filter(|d| d.of(id, kind) && d.index == point)
    {
        if drag.curve != drag.from {
            actions.push(set_action(cx.clip, index, kind, &drag.curve));
        }
        state.mpe.selection = PointSelection::default();
        state.mpe.last_kind = kind;
        return true;
    }
    false
}

/// How far a drag moves its points: beats and value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Move {
    pub(super) beats: f64,
    pub(super) value: f64,
}

/// With Shift, a drag keeps to the axis it moved furthest along, and a vertical one moves a
/// tenth as far.
pub(super) fn constrain(moved: Move, screen: Vec2, shift: bool) -> Move {
    if !shift {
        return moved;
    }
    if screen.x.abs() > screen.y.abs() {
        Move { value: 0.0, ..moved }
    } else {
        Move { beats: 0.0, value: moved.value * 0.1 }
    }
}

/// `from` with the `group`'s points (the one `grabbed` among them) moved by `delta`: kept inside
/// the note and the kind's range; for pitch on whole semitones when `snap`. A point another one
/// passes over goes. The result is in time order without two points at one offset.
pub(super) fn moved_points(
    from: &[ExpressionPoint],
    group: &BTreeSet<usize>,
    grabbed: usize,
    delta: Move,
    duration: f64,
    kind: ExpressionKind,
    snap: bool,
) -> Vec<ExpressionPoint> {
    let mut indices: BTreeSet<usize> = group.clone();
    indices.insert(grabbed);
    // Each moved point, with where it was.
    let moved: Vec<(f64, ExpressionPoint)> = indices
        .iter()
        .filter_map(|&i| from.get(i))
        .map(|p| {
            let value = p.value + delta.value;
            let value = if snap && kind == ExpressionKind::Pitch { value.round() } else { value };
            let offset = (p.offset + delta.beats).clamp(0.0, duration.max(0.0));
            (p.offset, ExpressionPoint { offset, value: kind.clamp(value).unwrap_or(p.value), ..*p })
        })
        .collect();
    // The points left behind, but those a moved point passed over or landed on.
    let mut out: Vec<ExpressionPoint> = from
        .iter()
        .enumerate()
        .filter(|(i, _)| !indices.contains(i))
        .map(|(_, p)| *p)
        .filter(|p| {
            !moved.iter().any(|(was, now)| {
                let (low, high) = if *was <= now.offset { (*was, now.offset) } else { (now.offset, *was) };
                (p.offset > low + GAP && p.offset < high - GAP) || (p.offset - now.offset).abs() <= GAP
            })
        })
        .collect();
    out.extend(moved.into_iter().map(|(_, p)| p));
    out.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    out.dedup_by(|later, earlier| (later.offset - earlier.offset).abs() <= GAP);
    out
}

/// `curve` without point `point`, and nothing else: the points left stay even when they are all
/// at the neutral value. A curve went whole once its points left were neutral, so deleting one of
/// two points on a flat line deleted both.
pub(super) fn removed(curve: &[ExpressionPoint], point: usize) -> Vec<ExpressionPoint> {
    let mut edited = curve.to_vec();
    if point < edited.len() {
        edited.remove(point);
    }
    edited
}

/// The menu of a right-clicked point: Edit value…, which then takes the value from the keyboard,
/// and Delete point.
fn point_menu(cx: &Cx<'_>, state: &mut PianoRollState, actions: &mut Vec<Action>) -> bool {
    let Some(menu) = state.mpe.menu.clone() else { return false };
    let Some(index) = cx.clip.notes.position(menu.note) else {
        state.mpe.menu = None;
        return false;
    };
    let Some(note) = cx.clip.notes.get(index) else { return false };
    let curve = own_curve(note, menu.kind).to_vec();
    let Some(point) = curve.get(menu.point).copied() else {
        state.mpe.menu = None;
        return false;
    };
    let mut close = false;
    let mut picked: Option<&'static str> = None;
    let mut typed = menu.text.clone();
    let id = Id::unique("piano-mpe-point-menu");
    let area = crate::kit::floating::area(cx.ui.ctx(), id, crate::kit::floating::Kind::Popup)
        .order(egui::Order::Foreground)
        .fixed_pos(menu.pos + Vec2::new(4.0, 4.0))
        .show(cx.ui.ctx(), |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_min_width(120.0);
                match &mut typed {
                    None => {
                        if crate::kit::menu::action(ui, "Edit value…", None, true).clicked() {
                            picked = Some("edit");
                        }
                        if crate::kit::menu::action(ui, "Delete point", None, true).clicked() {
                            picked = Some("delete");
                        }
                    }
                    Some(text) => {
                        crate::kit::menu::hint(
                            ui,
                            if menu.kind == ExpressionKind::Pitch { "Semitones" } else { "0 to 127" },
                        );
                        let field = ui.add(egui::TextEdit::singleline(text).desired_width(100.0));
                        field.request_focus();
                    }
                }
            });
        });
    match picked {
        Some("edit") => typed = Some(value_text(menu.kind, point.value).trim_end_matches(" st").to_owned()),
        Some("delete") => {
            actions.push(set_action(cx.clip, index, menu.kind, &removed(&curve, menu.point)));
            close = true;
        }
        _ => {}
    }
    if let Some(text) = &typed {
        let (enter, escape) = cx.ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if escape {
            close = true;
        } else if enter {
            if let Some(value) = parse_value(menu.kind, text) {
                let mut edited = curve.clone();
                if let Some(p) = edited.get_mut(menu.point) {
                    p.value = value;
                }
                actions.push(set_action(cx.clip, index, menu.kind, &edited));
            }
            close = true;
        }
    }
    // A press outside the menu closes it.
    let outside = cx.ui.input(|i| i.pointer.any_pressed())
        && cx.ui.ctx().pointer_latest_pos().is_some_and(|p| !area.response.rect.contains(p));
    if close || (outside && picked.is_none() && menu.text.is_some() == typed.is_some()) {
        state.mpe.menu = None;
    } else if let Some(open) = state.mpe.menu.as_mut() {
        open.text = typed;
    }
    true
}

/// A typed value: semitones (a `+` and ` st` allowed) for pitch, 0 to 127 for the lanes; `None`
/// when it is not a number. Kept in the kind's range.
pub(super) fn parse_value(kind: ExpressionKind, text: &str) -> Option<f64> {
    let cleaned = text.trim().trim_end_matches("st").trim().trim_start_matches('+');
    let number: f64 = cleaned.replace(',', ".").parse().ok()?;
    match kind {
        ExpressionKind::Pitch => kind.clamp(number),
        _ => kind.clamp(number / 127.0),
    }
}

/// Ctrl+A while MPE is on and one note is selected: every point of its curve last edited.
/// `false` when that does not apply, so the key selects every note as it does otherwise.
pub(super) fn select_all_points(clip: &PianoClip, state: &mut PianoRollState) -> bool {
    if state.expression.is_none() || state.selected.len() != 1 {
        return false;
    }
    let Some(&index) = state.selected.first() else { return false };
    let Some(note) = clip.notes.get(index).filter(|n| !n.muted) else { return false };
    let kind = state.mpe.last_kind;
    let count = own_curve(note, kind).len();
    if count == 0 {
        return false;
    }
    state.mpe.selection = PointSelection { note: clip.notes.id(index), kind: Some(kind), points: (0..count).collect() };
    true
}

/// The selected note a double-click at `pos` on the empty grid adds a point to: one whose time
/// takes in the pointer's beat, the one whose row is nearest.
pub(super) fn note_for_point(layout: &Layout, clip: &PianoClip, state: &PianoRollState, pos: Pos2) -> Option<usize> {
    let beat = layout.beat_at(pos.x);
    state
        .selected
        .iter()
        .filter_map(|&i| clip.notes.get(i).map(|n| (i, n)))
        .filter(|(_, n)| !n.muted && beat >= n.time && beat <= n.time + n.duration)
        .min_by(|(_, a), (_, b)| {
            let distance = |n: &Note| pitch_y(layout, f64::from(n.key)).map_or(f32::INFINITY, |y| (y - pos.y).abs());
            distance(a).total_cmp(&distance(b))
        })
        .map(|(i, _)| i)
}

/// The selected note a double-click at `pos` in a lane adds a point to: one whose time takes in
/// the pointer's beat, the latest to start.
pub(super) fn lane_note(layout: &Layout, clip: &PianoClip, state: &PianoRollState, pos: Pos2) -> Option<usize> {
    let beat = layout.beat_at(pos.x);
    state
        .selected
        .iter()
        .filter_map(|&i| clip.notes.get(i).map(|n| (i, n)))
        .filter(|(_, n)| !n.muted && beat >= n.time && beat <= n.time + n.duration)
        .max_by(|(_, a), (_, b)| a.time.total_cmp(&b.time))
        .map(|(i, _)| i)
}

/// Adds a point to note `index`'s `kind` curve where `pos` is, in `area`: a curve's first point
/// after the note's start also gets one at the start at the neutral value (the note's own
/// pitch), so the change starts from the note.
pub(super) fn add_point(
    layout: &Layout,
    clip: &PianoClip,
    grid: TimelineGrid,
    snap: bool,
    (index, kind, area): (usize, ExpressionKind, Rect),
    pos: Pos2,
) -> Option<Action> {
    let note = clip.notes.get(index)?;
    let offset = (beat_at(layout, grid, pos.x, snap) - note.time).clamp(0.0, note.duration.max(0.0));
    let value = value_at(layout, note, kind, area, pos.y, snap)?;
    let mut expression = note.expression().cloned().unwrap_or_default();
    if expression.curve(kind).is_empty() && offset > 0.0 {
        expression.set_point(kind, note.duration, 0.0, kind.neutral()).ok()?;
    }
    expression.set_point(kind, note.duration, offset, value).ok()?;
    Some(set_action(clip, index, kind, expression.curve(kind)))
}

/// `note.setExpression` for note `index` of the clip: `kind`'s whole curve becomes `curve`, a
/// curved point with its curvature as a third number.
pub(super) fn set_action(clip: &PianoClip, index: usize, kind: ExpressionKind, curve: &[ExpressionPoint]) -> Action {
    let mut params = clip.address.clone();
    if let Some(map) = params.as_object_mut() {
        map.insert("note".into(), json!(index));
        map.insert("kind".into(), json!(kind.name()));
        let points = curve
            .iter()
            .map(|p| if p.curve == 0.0 { json!([p.offset, p.value]) } else { json!([p.offset, p.value, p.curve]) })
            .collect();
        map.insert("points".into(), Value::Array(points));
    }
    Action::new("note.setExpression", params)
}

#[cfg(test)]
#[path = "expression_tests.rs"]
mod tests;
