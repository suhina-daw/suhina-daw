// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Arrangement view: a timeline of lanes, one per track, with the track headers on the right
//! (`docs/design/components.md` › Arrangement view). Track headers show more controls as a lane
//! grows. Like the Launcher view it draws data and turns gestures into [`Action`]s.

use std::collections::{HashMap, HashSet};

use egui::{Align2, Color32, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::{Value, json};
use suhina_engine::model::{ClipId, FadeCurve, FadeShape, Project, Rgb, TrackId};

use crate::arrangement::automation_lanes::{self as automation, LanesState};
use crate::arrangement::timeline::{ClipBox, Folds, Lane, Timeline, inside_lanes};
pub use crate::detail::piano_roll_grid::{GridMode, PianoGrid, Width};
use crate::interaction::color_picker;
use crate::interaction::commands;
use crate::interaction::drop::{DropProbe, DropTarget};
use crate::interaction::grid::ColumnKind;
use crate::interaction::menus::{self, TrackMenu};
use crate::interaction::nesting::{self, Place};
use crate::interaction::scroll::most_scroll_x;
use crate::interaction::timeline_grid::TimelineGrid;
use crate::kit::meter::{self, Meters};
use crate::kit::theme::{self, PAD, ROW};
use crate::kit::time_axis::{ARRANGEMENT_BEAT_WIDTHS, clamp_beat_width};
use crate::kit::waveform;
use crate::kit::widgets::{self, Action, Drag, volume_position};
use crate::kit::{menu, motion};

mod clip;
mod elapsed;
pub(crate) use clip::muted_clip_gray;
mod header;
mod header_layout;
mod lane_menu;
mod markers_loop;
mod send_drawer;
mod state;
mod tools;
mod value_controls;

use self::clip::*;
use crate::arrangement::gesture::*;

/// The color Main's automation lanes are drawn in: it has no track color of its own.
const MAIN_COLOR: Rgb = Rgb(150, 150, 150);
use self::header::*;
use self::lane_menu::*;
use self::markers_loop::*;
pub use self::state::*;
pub use self::tools::TOOL_ACTIONS;
use self::value_controls::*;
use crate::settings::track_sizes::{TrackSize, TrackSizes};

/// Width of the track header column: the default and how far it can be dragged.
pub const HEADER_COLUMN: f32 = 336.0;
const HEADER_COLUMN_RANGE: (f32, f32) = (160.0, 520.0);

/// The narrowest the header column may be: Suhina's least, or the theme's when it gives one, never
/// past `max_header`, what the view leaves for it.
fn header_least(max_header: f32) -> f32 {
    crate::kit::style_class::theme_header_min_width()
        .unwrap_or(HEADER_COLUMN_RANGE.0)
        .clamp(HEADER_COLUMN_RANGE.0, HEADER_COLUMN_RANGE.1)
        .min(HEADER_COLUMN_RANGE.1.min(max_header))
}
const RULER: f32 = ROW;
#[cfg(test)]
const DEFAULT_LANE: f32 = 40.0;
const MIN_LANE: f32 = 14.0;
const MAX_LANE: f32 = 400.0;
/// Empty space the lanes scroll on past the last track, however tall the tracks are, so the
/// grid and the drop area under them can always be reached.
const ROOM_BELOW_TRACKS: f32 = 120.0;
/// How much a point of wheel movement with Alt held grows the lanes (as a power of e).
const LANE_ZOOM_PER_POINT: f32 = 0.004;
/// Heights at which a header shows its next group (components › Track header levels).
const SHOWS_MIXER: f32 = 40.0;
const SHOWS_ROUTING: f32 = 70.0;
/// A track that plays notes shows its MIDI input under its routing from this height.
const SHOWS_MIDI_INPUT: f32 = 90.0;
const DROPDOWN: f32 = 15.0;
/// Padding inside a header: top and bottom, and the sides.
const HEADER_PAD_Y: f32 = 4.0;
const HEADER_ROW: f32 = 16.0;
const FIELD: f32 = 16.0;
const PAN_FIELD: f32 = 40.0;
/// The gap between a header's send knobs.
const SEND_GAP: f32 = 3.0;
const SEND_WIDTH: f32 = 64.0;
/// The least width a header's volume bar keeps: narrower, the header stacks it on its own row.
const LEAST_VOLUME: f32 = 72.0;
/// The least room a track's name keeps on a header's lower row before sends are left out.
const LEAST_NAME: f32 = 48.0;
const ON_TOGGLE: f32 = 30.0;
const SOLO: f32 = 26.0;
/// A group's fold triangle at the start of its header row.
const FOLD: f32 = 20.0;
/// How far a track inside a group is indented in its header, a level.
/// The track color's band down a header's left edge.
const COLOR_BAND: f32 = 6.0;
/// Points per beat: the default and the zoom range.
const DEFAULT_BEAT_WIDTH: f32 = 8.0;
/// From a whole song on screen to single samples of a short sound: at 4 000 points a beat, a beat
/// at 120 BPM is a quarter of a second, about three samples a point at 48 kHz.
/// How close grid lines may be drawn, in points: a finer grid coarsens until its lines are at
/// least this far apart (`docs/spec/arrangement-editing.md` › The grid).
const MIN_GRID_SPACING: f32 = 8.0;
/// Bars of empty timeline after the last clip.
const TAIL_BARS: f64 = 16.0;
const CLIP_GAIN_RANGE: (f64, f64) = (-70.0, 24.0);
/// A fade handle: the square drawn at a clip's top corner, and the area that takes the pointer.
const FADE_HANDLE: f32 = 7.0;
const FADE_HANDLE_HIT: f32 = 11.0;
/// A fade's curve handle: a round one half-way along the fade's line, on fades at least this wide.
const CURVE_HANDLE: f32 = 7.0;
const CURVE_HANDLE_MIN_FADE: f32 = 21.0;
/// The gain field at an audio clip's top right, and how far it stays from the clip's right edge
/// so the fade-out handle has room.
const GAIN_FIELD: Vec2 = Vec2::new(44.0, 12.0);
const GAIN_FIELD_INSET: f32 = 12.0;
/// The play start marker on the ruler: a triangle this wide and tall, pointing down.
const MARKER: Vec2 = Vec2::new(9.0, 6.0);
/// The row of arrangement markers under the ruler, and the widest a marker's name tag gets.
const MARKER_ROW: f32 = 16.0;
const MARKER_TAG_MAX: f32 = 120.0;
/// The loop brace row under the ruler, the brace's bar in it, and how near an end of the brace
/// the pointer grabs that end.
const LOOP_ROW: f32 = 14.0;

/// The loop row's height: room for `loop-region { height }` when the theme makes the bar
/// thicker than the native row allows (up to 40 points).
fn loop_row_height() -> f32 {
    let el = crate::kit::element::LOOP_REGION.enter();
    el.style().and_then(|c| c.height).map_or(LOOP_ROW, |h| (h + 6.0).clamp(LOOP_ROW, 40.0))
}
const LOOP_BAR: f32 = 6.0;
/// How far from an end of a loop bar, in points, a drag takes that end rather than the whole bar:
/// this far out from the end and in from it, the inner part at most a third of the bar's width so
/// a short bar keeps a middle to move it by.
pub(crate) const LOOP_END_GRAB: f32 = 10.0;

/// The part of a loop bar (the Arrangement's loop brace, the audio editor's loop row) a press
/// takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoopBarPart {
    Start,
    End,
    Body,
}

/// The part of a loop bar drawn from `left` to `right` (in points) that a press at `x` takes:
/// an end within [`LOOP_END_GRAB`] of it, outside or in (the inner part at most a third of the
/// bar), the body between; `None` beside it.
pub(crate) fn loop_bar_part(x: f32, left: f32, right: f32) -> Option<LoopBarPart> {
    let (left, right) = (left.min(right), left.max(right));
    let inner = LOOP_END_GRAB.min((right - left) / 3.0);
    if x < left - LOOP_END_GRAB || x > right + LOOP_END_GRAB {
        None
    } else if x <= left + inner {
        Some(LoopBarPart::Start)
    } else if x >= right - inner {
        Some(LoopBarPart::End)
    } else {
        Some(LoopBarPart::Body)
    }
}

thread_local! {
    /// The `background-color` of `arrangement` and of `arrangement[kind="panel"]`, read once a
    /// frame ([`read_surfaces`]): what the view draws over the region it is in.
    static SURFACES: std::cell::Cell<(Color32, Color32)> =
        const { std::cell::Cell::new((Color32::TRANSPARENT, Color32::TRANSPARENT)) };
}

/// Reads the view's two surfaces from the sheet, with `arrangement` in scope: the window's color
/// and the panels'.
fn read_surfaces() {
    let window = crate::kit::element::ARRANGEMENT.look().background();
    let panel = crate::kit::element::ARRANGEMENT.attribute("kind", "panel").look().background();
    SURFACES.with(|cell| cell.set((window, panel)));
}

/// What the view draws under its grid, empty lanes and dimmed rows: the color of the region it
/// is in where that has one, else the base sheet's `arrangement` background.
pub(crate) fn window_surface() -> Color32 {
    crate::kit::style_class::surface_or(SURFACES.with(std::cell::Cell::get).0)
}

/// What the view draws its panels, headers and rows over ([`window_surface`]): `arrangement[kind="panel"]`.
pub(crate) fn panel_surface() -> Color32 {
    crate::kit::style_class::surface_or(SURFACES.with(std::cell::Cell::get).1)
}

/// The color of the grid's lines on a bar (`major`) or between bars: `grid-line[kind="bar"]`
/// and `grid-line[kind="beat"]`'s own `color`, else the sheet's grid color (their base `color`)
/// faded into the view so the lines stay under the clips. Read once a frame, for every line of
/// its kind.
fn grid_color(major: bool) -> Color32 {
    let look = crate::kit::element::GRID_LINE.attribute("kind", if major { "bar" } else { "beat" }).look();
    look.own_color_or(motion::mix(window_surface(), look.color(), if major { 0.55 } else { 0.35 }))
}

/// The color of a line of `kind` between the view's rows and bands, `separator[kind]`.
fn line_color(kind: &str) -> Color32 {
    crate::kit::element::SEPARATOR.attribute("kind", kind).look().color()
}

/// The height of a clip's name bar, and the least a clip's height must be to have a body under
/// it for selecting time.
const CLIP_NAME_BAR: f32 = 22.0;
/// The waveform zoom slider's track width, in the header column's corner.
const WAVEFORM_ZOOM_WIDTH: f32 = 72.0;
/// The width of the project's swing slider beside it.
const SWING_WIDTH: f32 = 60.0;
/// The grid's lines this frame, as (x, on a bar), for the clips' bodies.
/// The waveform zoom this frame, for `paint_clip`.
/// The waveform zoom's range.
pub const WAVEFORM_ZOOM_RANGE: (f32, f32) = (1.0, 16.0);

/// `zoom` a step of the keys or the wheel up (`steps` > 0) or down, kept in its range.
pub fn waveform_zoom_step(zoom: f32, steps: i32) -> f32 {
    (zoom * 1.25f32.powi(steps)).clamp(WAVEFORM_ZOOM_RANGE.0, WAVEFORM_ZOOM_RANGE.1)
}
const CLIP_BODY_LEAST: f32 = 36.0;

/// `#RRGGBB`, as color parameters take it.
fn hex(suhina_engine::model::Rgb(r, g, b): suhina_engine::model::Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// What a clip shows that a drag in progress changes before the project does: its gain and its
/// fades.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    gain_db: f64,
    fade_in: f64,
    fade_out: f64,
    fade_in_curve: FadeCurve,
    fade_out_curve: FadeCurve,
}

impl Shown {
    fn of(clip: &ClipBox) -> Self {
        Self {
            gain_db: clip.audio_view.as_ref().map_or(0.0, |v| v.gain_db),
            fade_in: clip.fade_in,
            fade_out: clip.fade_out,
            fade_in_curve: clip.fade_in_curve,
            fade_out_curve: clip.fade_out_curve,
        }
    }

    fn curve(&self, edge: FadeEdge) -> FadeCurve {
        match edge {
            FadeEdge::In => self.fade_in_curve,
            FadeEdge::Out => self.fade_out_curve,
        }
    }
}

/// A lane on screen this frame: its track, where it is, and whether it can take notes or audio.
#[derive(Debug, Clone, Copy)]
struct Row {
    /// The lane that owns the row's header.
    track: TrackId,
    /// The track a clip on this row belongs to: the one a folded group's row stands in for.
    clips: TrackId,
    time: Rect,
    clip: Rect,
    /// The row with its take and automation lanes under it, down to the next row: a time
    /// selection painted over any of it is on the track (#1322).
    span: egui::Rangef,
    /// A folded group's row: where the group is in `Timeline::lanes` and how many lanes are
    /// inside it. Its row stands for all of them, so a selection over it takes every one.
    folded: Option<(usize, usize)>,
}

impl DrawnLane {
    /// The lanes (indexes in `Timeline::lanes`) whose clips this row stands for: a folded
    /// group's own and every lane inside it, at any depth, else the lane whose clips it draws.
    fn covered(&self) -> std::ops::Range<usize> {
        if self.folded { self.lane..self.lane + 1 + self.children } else { self.clips..self.clips + 1 }
    }
}

/// The tracks a selection painted over `row` is on: those of every lane a folded group's row
/// stands for, or the one whose clips the row draws.
fn row_tracks(row: &Row, lanes: &[Lane]) -> Vec<TrackId> {
    match row.folded {
        Some((lane, inside)) => lanes.iter().skip(lane).take(inside + 1).map(|l| l.track).collect(),
        None => vec![row.clips],
    }
}

/// A drop after an open container follows its visible subtree, including the last
/// descendant's takes/automation; folded groups and ordinary tracks keep their row edge.
fn track_drop_after(row: &Row, rows: &[Row], lanes: &[Lane]) -> f32 {
    if row.folded.is_none()
        && let Some(index) = lanes.iter().position(|lane| lane.track == row.track && lane.kind == ColumnKind::Group)
        && let Some(last) = lanes
            .iter()
            .skip(index + 1)
            .take(inside_lanes(lanes, index))
            .filter_map(|lane| rows.iter().find(|row| row.track == lane.track))
            .next_back()
    {
        last.span.max - 0.5
    } else {
        row.time.bottom() + 0.5
    }
}

/// The clips a selection rectangle `whole` touches on `row`, whole: on a folded group's row, any
/// clip of a track inside it whose time it crosses, as the row draws them all in thin bands.
fn row_picks(row: &Row, lanes: &[Lane], whole: Rect, x_of: &dyn Fn(f64) -> f32) -> Vec<(TrackId, ClipId)> {
    let tracks = row_tracks(row, lanes);
    lanes
        .iter()
        .filter(|lane| tracks.contains(&lane.track))
        .flat_map(|lane| {
            lane.clips.iter().map(move |clip| {
                let space = if row.folded.is_none() && clip.rows > 1 {
                    sub_row(row.time, clip.row, clip.rows)
                } else {
                    row.time
                };
                ((lane.track, clip.id), clip_rect(space, clip.start, clip.length, x_of))
            })
        })
        .filter(|(_, r)| r.intersects(whole))
        .map(|(key, _)| key)
        .collect()
}

/// One lane the view draws: the lane that owns its header and the lane whose clips it shows. A
/// folded group hides the lanes inside it and takes the clips of the one track it stands in for
/// (`docs/spec/arrangement-editing.md` › Folded groups).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DrawnLane {
    /// Where the lane is in `Timeline::lanes`.
    lane: usize,
    /// Where the lane whose clips the row draws is: the same one, unless a fold stands in.
    clips: usize,
    /// How many lanes are inside this one (0 for a track that holds none).
    children: usize,
    /// Whether this is a group whose tracks are folded away.
    folded: bool,
}

/// The lanes the view draws, in order: every lane, minus those inside a folded group, whose row
/// instead shows the clips of the track the fold stands in for.
fn drawn_lanes(lanes: &[Lane], folds: &Folds) -> Vec<DrawnLane> {
    let mut out: Vec<DrawnLane> = Vec::new();
    // The lanes the last one is inside, innermost last: their depth, and whether they are folded.
    let mut open: Vec<(usize, bool)> = Vec::new();
    for (index, lane) in lanes.iter().enumerate() {
        // An FX track at the end is a fixed row along the bottom, not a lane in the list.
        if lane.docked {
            continue;
        }
        while open.last().is_some_and(|(depth, _)| lane.depth <= *depth) {
            open.pop();
        }
        if open.iter().any(|(_, folded)| *folded) {
            continue;
        }
        let children = inside_lanes(lanes, index);
        let folded = lane.kind == ColumnKind::Group && children > 0 && folds.is_folded(lane.track);
        let clips = match folded.then(|| folds.shown(lane.track)).flatten() {
            Some(show) => lanes.iter().position(|l| l.track == show).unwrap_or(index),
            None => index,
        };
        out.push(DrawnLane { lane: index, clips, children, folded });
        open.push((lane.depth, folded));
    }
    out
}

/// The beat width after zooming by `factor`, within [`ARRANGEMENT_BEAT_WIDTHS`], or out as far as
/// `fits` (the width that shows the whole project) when that is narrower: a long project, songs
/// laid end to end, is always seen whole.
fn zoomed(beat_width: f32, factor: f32, fits: f32) -> f32 {
    let least = ARRANGEMENT_BEAT_WIDTHS.start().min(fits.max(0.001));
    clamp_beat_width(beat_width * factor, &(least..=*ARRANGEMENT_BEAT_WIDTHS.end()))
}

/// Zooms by `factor` around the point `offset` points right of the timeline's left edge: the
/// new beat width and horizontal scroll, which keep the beat under that point where it was.
fn zoom_at(beat_width: f32, scroll_x: f32, offset: f32, factor: f32, fits: f32) -> (f32, f32) {
    let beat = (offset + scroll_x) / beat_width;
    let width = zoomed(beat_width, factor, fits);
    (width, beat * width - offset)
}

/// The Arrangement's grid keys: snap, narrower, wider, triplets (Ctrl+4, 1, 2, 3 by default).
pub const GRID_KEYS: [&str; 4] =
    ["arrangement.gridSnap", "arrangement.gridNarrow", "arrangement.gridWiden", "arrangement.gridTriplet"];

/// What the Arrangement's grid key `action` makes of `grid`, if it is one.
pub fn grid_key(action: &str, grid: PianoGrid) -> Option<PianoGrid> {
    Some(match action {
        "arrangement.gridNarrow" => grid.narrower(),
        "arrangement.gridWiden" => grid.wider(),
        "arrangement.gridTriplet" => grid.toggle_triplet(),
        "arrangement.gridSnap" => grid.toggle_snap(),
        _ => return None,
    })
}

/// The Arrangement's grid as it is drawn and snapped to at `beat_width` points a beat: an
/// adaptive grid's step for the zoom, or a fixed value's, coarsened until its lines are at least
/// [`MIN_GRID_SPACING`] apart. With snapping off the lines are still drawn and nothing snaps.
pub fn arrangement_grid(chosen: PianoGrid, beat_width: f32, bar_beats: f64) -> TimelineGrid {
    let grid = grid_of_step(chosen.step(beat_width, bar_beats), beat_width, bar_beats);
    TimelineGrid { snaps: grid.snaps && chosen.snap, ..grid }
}

/// A grid of `step` beats at `beat_width` (0 or less: beats and bars by the zoom, no snapping).
pub fn grid_of_step(step: f64, beat_width: f32, bar_beats: f64) -> TimelineGrid {
    TimelineGrid::new(step, beat_width, bar_beats, MIN_GRID_SPACING)
}

/// Where a click `raw` beats into the ruler puts the play start marker: on `grid`, or where it
/// was with `free` (Alt held); never before the start.
fn ruler_beat(raw: f64, grid: TimelineGrid, free: bool) -> f64 {
    let free = free || !grid.snaps;
    let beat = grid.place(raw, free, false);
    // Free clicks keep a thousandth of a beat, as the engine reports it.
    let beat = if free { (beat * 1000.0).round() / 1000.0 } else { beat };
    if beat.is_finite() { beat.max(0.0) } else { 0.0 }
}

/// Where a click `raw` beats into a clip's body, from `clip_start` to `clip_end`, puts the play
/// start marker: on the grid line nearest to it, so a click that misses a line still lands on it.
/// A nearest line at or past the clip's end gives the line before the click instead, and nothing
/// lands before the clip's start, so a click on the clip never plays from outside it.
fn clip_body_beat(raw: f64, clip_start: f64, clip_end: f64, grid: TimelineGrid, free: bool) -> f64 {
    let free = free || !grid.snaps;
    let beat = if free {
        (raw * 1000.0).round() / 1000.0
    } else {
        let nearest = grid.place(raw, false, false);
        if nearest < clip_end - 1e-9 { nearest } else { grid.place(raw, false, true) }
    };
    let beat = beat.max(clip_start);
    if beat.is_finite() { beat.max(0.0) } else { 0.0 }
}

fn rgb(color: suhina_engine::model::Rgb) -> Color32 {
    Color32::from_rgb(color.0, color.1, color.2)
}

/// Draws the Arrangement view in the space left in `ui` and adds what the user asked for to
/// `actions`.
/// The grid's `lines` (x, on a bar) inside `rect`, drawn over a `fill` laid over the grid (the
/// selection color of a time selection or a selected clip): faint lines of the ink that reads on
/// it, stronger on the bars, so the grid stays in sight whatever the fill.
pub(crate) fn grid_over(painter: &egui::Painter, rect: Rect, lines: &[(f32, bool)], fill: Color32) {
    let ink = theme::text_on(fill.to_opaque());
    let (beat, bar) = (ink.gamma_multiply(0.14), ink.gamma_multiply(0.3));
    for &(x, on_bar) in lines.iter().filter(|(x, _)| *x > rect.left() + 0.5 && *x < rect.right() - 0.5) {
        painter.vline(x, rect.y_range(), theme::hairline(if on_bar { bar } else { beat }));
    }
}

pub fn show(ui: &mut Ui, timeline: &Timeline, state: &mut ArrangementViewState, actions: &mut Vec<Action>) {
    let arrangement = crate::kit::element::ARRANGEMENT.enter();
    read_surfaces();
    // Clips' parts are read again each frame: the sheet or the clips may have changed.
    state.clip_parts.borrow_mut().clear();
    let mut styled_ui = arrangement.ui(ui);
    let ui = &mut *styled_ui;

    // What was selected since the last frame (here or by a key) is the one selection.
    state.settle_selections();
    // The lanes' menus show the Arrangement's grid and change it.
    if let Some(picked) = state.automation.grid_picked.take() {
        state.grid = picked;
    }
    state.automation.grid = state.grid;
    state.automation.grid_keys = state.grid_keys.clone();
    // A released edge whose trim never came (refused, undone at once) is let go of in a while.
    if let Some(released) = state.edge_released.as_mut() {
        released.3 = released.3.saturating_sub(1);
        if released.3 == 0 {
            state.edge_released = None;
            state.stretch_released = None;
        }
    }
    // Showing one track, the view is not scrolled down; where it was is kept for later.
    let scrolled = state.scroll.y;
    if state.focus.is_some() {
        state.scroll.y = 0.0;
    }
    show_lanes(ui, &arrangement, timeline, state, actions);
    if state.focus.is_some() {
        state.scroll.y = scrolled;
    }
    // Every widget has had its release by now, this frame's included (#1158).
    state.gesture.settle(ui.input(|i| i.pointer.any_down()));
    // The line a drag holds, for the headers and panels: they are drawn before the lanes move
    // it, so a change is drawn again at once (#811).
    let dragged = state.automation.take_drawn_drag();
    if dragged != state.automation.dragged {
        state.automation.dragged = dragged;
        ui.ctx().request_repaint();
    }
}

/// `arrangement` is the view's element, entered by [`show`].
fn show_lanes(
    ui: &mut Ui,
    arrangement: &crate::kit::element::Entered,
    timeline: &Timeline,
    state: &mut ArrangementViewState,
    actions: &mut Vec<Action>,
) {
    // The track lanes shown: every one but the return tracks, or only the focused one.
    let focus = state.focus;
    let whole = ui.available_rect_before_wrap();
    ui.allocate_rect(whole, Sense::hover());
    // With the piano roll pulled over the whole window the view has no height: it draws nothing
    // and takes no pointer, so its ruler never sits over the splitter and takes its double-click.
    if whole.height() < 1.0 {
        return;
    }
    // The view's own background, over the window's (#1233), under its toolbar too; the view is
    // laid out in its content box, inside its border and padding (#1336).
    let inside = arrangement.paint(&ui.painter_at(whole), whole).content;
    // The toolbar along the top, when it is on (#991); the view under it.
    let mut area = if state.toolbar && inside.height() > tools::TOOLBAR * 2.0 {
        let bar = Rect::from_min_size(inside.min, Vec2::new(inside.width(), tools::TOOLBAR));
        tools::toolbar(ui, bar, state);
        Rect::from_min_max(Pos2::new(inside.left(), bar.bottom() + 1.0), inside.max)
    } else {
        inside
    };
    // The playhead's look, `playhead { color; width }`, taken before anything else in the view:
    // the style tree holds a bounded number of elements a frame (ADR 0031), and zoomed far out
    // the clips of a large project fill it, so the playhead, drawn last over them, got no style
    // and was drawn transparent.
    let playhead_stroke = {
        let el = crate::kit::element::PLAYHEAD.enter();
        let color = el.color();
        match el.style().and_then(|c| c.width) {
            Some(width) if width > 0.0 => Some(egui::Stroke::new(width.min(8.0), color)),
            Some(_) => None,
            None => Some(theme::hairline(color)),
        }
    };

    // The header column, on either side, and the timeline beside it.
    let max_header = (area.width() - 120.0).max(HEADER_COLUMN_RANGE.0);
    state.header_width = state.header_width.clamp(header_least(max_header), HEADER_COLUMN_RANGE.1.min(max_header));
    let (headers, time_x) = if state.headers_left {
        let headers = egui::Rangef::new(area.left(), area.left() + state.header_width);
        (headers, egui::Rangef::new(headers.max + 1.0, area.right()))
    } else {
        let headers = egui::Rangef::new(area.right() - state.header_width, area.right());
        (headers, egui::Rangef::new(area.left(), headers.min - 1.0))
    };
    let mut time = Rect::from_x_y_ranges(time_x, area.y_range());
    let ruler = Rect::from_min_size(time.min, Vec2::new(time.width(), RULER));
    let loop_row =
        Rect::from_min_size(Pos2::new(time.left(), ruler.bottom() + 1.0), Vec2::new(time.width(), loop_row_height()));
    let marker_row =
        Rect::from_min_size(Pos2::new(time.left(), loop_row.bottom() + 1.0), Vec2::new(time.width(), MARKER_ROW));
    // The FX tracks at the end and the main track are fixed rows along the bottom.
    let has_returns = timeline.lanes.iter().any(|l| l.kind == ColumnKind::Return);
    let returns: Vec<&Lane> =
        timeline.lanes.iter().filter(|l| l.docked && focus.is_none() && !state.returns_hidden).collect();
    let main_volume_db = timeline.main_volume_db.filter(|_| focus.is_none());
    // The tracks in their groups, and those a folded group hides.
    let places: Vec<Place> = timeline.lanes.iter().map(Lane::place).collect();
    // The lanes the view draws: a folded group stands in for one of its tracks and hides the
    // rest; with the piano roll pulled to the top, the focused track alone.
    let drawn: Vec<DrawnLane> = match focus {
        None => {
            let mut drawn = drawn_lanes(&timeline.lanes, &state.folds);
            drawn.retain(|d| timeline.lanes.get(d.lane).is_none_or(|l| !state.hides(l)));
            drawn
        }
        Some(f) => timeline
            .lanes
            .iter()
            .position(|l| l.track == f && !l.docked)
            .map(|lane| DrawnLane { lane, clips: lane, children: inside_lanes(&timeline.lanes, lane), folded: false })
            .into_iter()
            .collect(),
    };
    state.send_drawer.prepare(timeline, state.send_panel);
    // Each return its own height (a row by default, its bottom edge dragged to change it), the
    // main track a row.
    let returns_height =
        returns.iter().map(|l| state.return_height(l.track) + 1.0 + state.below(l.track, timeline)).sum::<f32>();
    let main_rows = if main_volume_db.is_some() {
        state.main_height + 1.0 + state.automation.height(TrackId::MAIN, &timeline.automation)
    } else {
        0.0
    };
    let fixed_height = returns_height + main_rows;
    // Leave the focused lane intact and keep the fixed rows inside their half of the view.
    let room = area.bottom() - marker_row.bottom() - 1.0;
    let elapsed_strip = if focus.is_none()
        && timeline.tempo.is_some()
        && area.height() > 180.0
        && room - elapsed::HEIGHT >= 2.0 * fixed_height
    {
        let bottom = area.bottom();
        area.max.y -= elapsed::HEIGHT;
        time.max.y = area.max.y;
        Some(Rect::from_x_y_ranges(area.x_range(), egui::Rangef::new(area.bottom(), bottom)))
    } else {
        None
    };
    let painter = ui.painter_at(area);
    // They take at most half the room under the rulers, so the track lanes never vanish under
    // them in a short view.
    let room = (area.bottom() - marker_row.bottom() - 1.0).max(0.0);
    let fixed_top = (area.bottom() - fixed_height.min(room / 2.0)).max(marker_row.bottom() + 1.0);
    let fixed = Rect::from_min_max(Pos2::new(area.left(), fixed_top), area.max);
    // Main keeps the bottom of them; the returns have the room above it and scroll there when it is
    // too short for them all, so no lane lies over another one (#1798).
    let returns_bottom = (fixed.bottom() - main_rows).max(fixed.top());
    let returns_area = Rect::from_min_max(fixed.min, Pos2::new(fixed.right(), returns_bottom));
    let returns_past = (returns_height - returns_area.height()).max(0.0);
    let lanes_area =
        Rect::from_min_max(Pos2::new(area.left(), marker_row.bottom() + 1.0), Pos2::new(area.right(), fixed_top - 1.0));
    let bar_beats = if timeline.bar_beats > 0.0 { timeline.bar_beats } else { 4.0 };
    // What a surface's Transport zoom needs: the view's real width and the width that shows the
    // project whole, neither of which the scroll and the last zoom can stand in for.
    state.viewport_width = time.width();
    let whole = (timeline.end + TAIL_BARS * bar_beats).max(1.0);
    state.fit_beat_width = (time.width() / whole as f32).max(0.001);
    state.return_tracks = timeline.lanes.iter().filter(|lane| lane.docked).map(|lane| lane.track).collect();

    let ruler_response = ui.interact(ruler, Id::unique("arrangement-ruler"), Sense::click_and_drag());
    // Lock the axis once, before laying out the grid and clips. A sideways drag keeps
    // selecting even if it crosses into the lanes.
    if ruler_response.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        && let Some(pointer) = ruler_response.interact_pointer_pos()
    {
        let delta = pointer - origin;
        if delta.y.abs() > delta.x.abs() {
            state.gesture.begin(Gesture::RulerZoom { origin, width: state.beat_width, scroll: state.scroll.x });
        } else {
            let grid = arrangement_grid(state.grid, state.beat_width, bar_beats);
            let free = ui.input(|i| i.modifiers.alt);
            let raw = f64::from((origin.x - time.left() + state.scroll.x) / state.beat_width);
            state.gesture.begin(Gesture::RulerSelect { from: ruler_beat(raw, grid, free), kept: None });
        }
    }
    // The drag owns horizontal navigation through its release frame. Vertical scrolling stays live.
    let ruler_zoom = matches!(state.gesture.get(), Some(Gesture::RulerZoom { .. }));
    if let Some(&Gesture::RulerZoom { origin, width, scroll }) = state.gesture.get() {
        if let Some(pointer) = ui.ctx().pointer_latest_pos() {
            let factor = crate::kit::time_axis::ruler_zoom_factor(pointer.y - origin.y);
            (state.beat_width, state.scroll.x) =
                zoom_at(width, scroll, origin.x - time.left(), factor, state.fit_beat_width);
            state.zoom_reach = f64::from((state.scroll.x + time.width()) / state.beat_width);
        }
        if ui.input(|i| !i.pointer.primary_down()) {
            state.gesture.end_if(|g| matches!(g, Gesture::RulerZoom { .. }));
        }
    }

    // Zoom around the pointer with Ctrl and the wheel, lane heights with Alt and the wheel; the
    // wheel alone scrolls, over a value field too. Ctrl and the wheel over a value field are the
    // field's (`value_areas`), so the view leaves them alone.
    let fields = std::mem::take(&mut state.value_areas);
    let sends = std::mem::take(&mut state.send_scroll_areas);
    if let Some(pointer) = widgets::pointer_over(ui, area) {
        let over_field = (fields.iter().any(|rect| rect.contains(pointer)) && widgets::wheel_moves_value(ui))
            || (sends.iter().any(|rect| rect.contains(pointer)) && ui.input(|i| i.modifiers.shift))
            || state.zoom_area.is_some_and(|rect| rect.contains(pointer));
        let zoom = ui.input(|i| i.zoom_delta());
        if !ruler_zoom && zoom != 1.0 && time.contains(pointer) && !over_field {
            // The width that shows the project whole, its last clip and the tail after it.
            let whole = (timeline.end + TAIL_BARS * bar_beats).max(1.0);
            let fits = time.width() / whole as f32;
            (state.beat_width, state.scroll.x) =
                zoom_at(state.beat_width, state.scroll.x, pointer.x - time.left(), zoom, fits);
            state.zoom_reach = f64::from((state.scroll.x + time.width()) / state.beat_width);
        }
        let (alt, wheel) = ui.input(|i| (i.modifiers.alt, i.smooth_scroll_delta()));
        if over_field {
            // Nothing: the field the pointer is over took the wheel.
        } else if alt {
            // Some systems turn Alt and the wheel into a sideways scroll; either axis zooms.
            let steps = if wheel.y == 0.0 { wheel.x } else { wheel.y };
            let factor = (steps * LANE_ZOOM_PER_POINT).exp();
            if steps != 0.0 && pointer.y > fixed.top() {
                // Over the returns and the main track, which the tracks' scroll leaves alone: their
                // own rows.
                let offset = if pointer.y < returns_area.bottom() {
                    pointer.y - returns_area.top() + state.returns_scroll
                } else {
                    pointer.y - returns_area.bottom() + returns_height
                };
                state.zoom_fixed(&returns, timeline, factor, offset, lanes_area.height());
            } else if steps != 0.0 && pointer.y > lanes_area.top() {
                let lanes: Vec<&Lane> = drawn.iter().filter_map(|d| timeline.lanes.get(d.lane)).collect();
                // A row made taller past the bottom keeps its bottom in view, and its top first.
                if let Some((top, height)) = state.zoom_wheel(&lanes, timeline, factor, pointer.y - lanes_area.top())
                    && top + height > state.scroll.y + lanes_area.height()
                {
                    state.scroll.y = (top + height - lanes_area.height()).min(top);
                }
            }
        } else {
            // Track controls have their own horizontal send navigation. Only the
            // timeline owns horizontal arrangement scrolling; vertical lanes stay linked.
            if !ruler_zoom && time.contains(pointer) {
                state.scroll.x -= wheel.x;
            }
            if returns_past > 0.5 && returns_area.y_range().contains(pointer.y) {
                state.returns_scroll -= wheel.y;
            } else {
                state.scroll.y -= wheel.y;
            }
        }
    }
    state.returns_scroll = state.returns_scroll.clamp(0.0, returns_past);
    // Free movement with the middle button held: the timeline follows the pointer both ways.
    let (middle_pressed, middle_down, delta) = ui.input(|i| {
        (
            i.pointer.button_pressed(egui::PointerButton::Middle),
            i.pointer.button_down(egui::PointerButton::Middle),
            i.pointer.delta(),
        )
    });
    if middle_pressed {
        state.panning = widgets::pointer_over(ui, time).is_some_and(|p| p.y > ruler.top());
    }
    if !middle_down {
        state.panning = false;
    }
    if state.panning {
        state.scroll -= delta;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let content_height: f32 = drawn
        .iter()
        .filter_map(|d| timeline.lanes.get(d.lane))
        .map(|l| state.height(l) + 1.0 + state.below(l.track, timeline))
        .sum();
    let content_beats = timeline.end + TAIL_BARS * bar_beats;
    state.scroll.x =
        state.scroll.x.clamp(0.0, most_scroll_x(content_beats, state.zoom_reach, state.beat_width, time.width()));
    // A track asked to be shown comes into view, its whole row when it fits (#918).
    if let Some(track) = state.reveal.take() {
        let mut top = 0.0;
        for lane in drawn.iter().filter_map(|d| timeline.lanes.get(d.lane)) {
            let height = state.height(lane) + 1.0 + state.below(lane.track, timeline);
            if lane.track == track {
                if top < state.scroll.y {
                    state.scroll.y = top;
                } else if top + height > state.scroll.y + lanes_area.height() {
                    state.scroll.y = top + height - lanes_area.height();
                }
                break;
            }
            top += height;
        }
    }
    // An automation lane made taller past the bottom keeps its edge in view (#1322).
    state.scroll.y += state.automation.take_follow_resize(lanes_area);
    state.scroll.y = state.scroll.y.clamp(0.0, (content_height + ROOM_BELOW_TRACKS - lanes_area.height()).max(0.0));

    let (scroll_x, beat_width) = (state.scroll.x, state.beat_width);
    let axis = crate::kit::time_axis::TimeViewport::scrolled(time.left(), scroll_x, beat_width);
    let x_of = move |beat: f64| axis.x_of(beat);
    let first_beat = f64::from(state.scroll.x / state.beat_width);
    // The grid at this zoom: what is drawn is what snaps.
    let grid = arrangement_grid(state.grid, state.beat_width, bar_beats);
    let last_beat = f64::from((state.scroll.x + time.width()) / state.beat_width);

    // Ruler: bar numbers through the time-signature changes, a line at each labelled bar.
    // `ruler` styles it: its background, `color` for the bar numbers, `border-color` for
    // their lines; `ruler` is its artwork (nine-sliced when the SVG says so).
    let ruler_style = crate::kit::element::RULER.enter();
    if !crate::kit::skin::paint_as(
        &ruler_style,
        &painter,
        ruler,
        "ruler",
        crate::kit::skin::State::Normal,
        ruler_style.color_or(crate::kit::element::caption_ink()),
    ) {
        ruler_style.paint_with(
            &painter,
            ruler,
            crate::kit::element::Native {
                radius: 0.0,
                fill: crate::kit::style_class::surface_or(ruler_style.background()),
            },
        );
    }
    let ruler_ink = ruler_style.color_or(crate::kit::element::caption_ink());
    let ruler_line = ruler_style.border();
    // `ruler-number` (its `color`, `font-size`, `display: none`) and `ruler-tick` (its `color`
    // and `width`, `width: 0` hides it) inside `ruler`.
    let (number_ink, number_size, number_shown) = {
        let number = crate::kit::element::RULER_NUMBER.enter();
        let style = number.style();
        (
            number.color_or(ruler_ink),
            style.as_ref().filter(|s| s.authored.font_size).map_or(theme::TEXT_SMALL, |s| s.font_size),
            style.as_ref().is_none_or(|s| s.visible),
        )
    };
    let ruler_tick = {
        let tick = crate::kit::element::RULER_TICK.enter();
        let style = tick.style();
        let ink = tick.color_or(ruler_line);
        let width = style.as_ref().and_then(|s| s.width).map_or(1.0, |w| w.clamp(0.0, 4.0));
        egui::Stroke::new(width, if style.as_ref().is_some_and(|s| s.authored.color) { ink } else { ruler_line })
    };
    drop(ruler_style);
    let meter = &timeline.meter;
    let bar_width = bar_beats as f32 * state.beat_width;
    let label_every = [1u32, 2, 4, 8, 16, 32, 64].into_iter().find(|n| *n as f32 * bar_width >= 40.0).unwrap_or(128);
    let first_bar = meter.position(first_beat).bar;
    let last_bar = meter.position(last_beat).bar.saturating_add(1);
    let ruler_painter = painter.with_clip_rect(ruler);
    // The grid covers the tracks and the fixed rows, not the empty space below the tracks.
    let tracks_bottom = (lanes_area.top() - state.scroll.y + content_height).min(lanes_area.bottom());
    state.below_tracks = (lanes_area.bottom() - tracks_bottom > 4.0).then_some((tracks_bottom, lanes_area.bottom()));
    // A clip carried into it: the new track it would make, outlined where it would go.
    if let Some((top, bottom)) = state.below_tracks
        && state.gesture.clip().copied().is_some_and(|d| d.new_track)
    {
        let band = Rect::from_x_y_ranges(time.x_range(), egui::Rangef::new(top + 2.0, (top + 42.0).min(bottom)));
        let target = crate::kit::element::DROP_TARGET.attribute("kind", "area").look();
        painter.rect_filled(band, 2.0, target.background_or(target.color().gamma_multiply(0.12)));
        let outline = target.color();
        painter.rect_stroke(band, 2.0, theme::hairline(outline), egui::StrokeKind::Inside);
        widgets::text_in(
            &painter,
            band.shrink2(Vec2::new(8.0, 0.0)),
            Align2::LEFT_CENTER,
            "New track",
            theme::ui_font(theme::TEXT_SMALL),
            target.color_or(crate::kit::element::caption_ink()),
        );
    }
    // The grid runs on under the last track, through the empty space, so a drop or a double-click
    // there is placed against the same lines as on a lane.
    let grid_bands =
        [egui::Rangef::new(lanes_area.top(), lanes_area.bottom()), egui::Rangef::new(fixed.top(), fixed.bottom())];
    let grid_painter = painter
        .with_clip_rect(Rect::from_x_y_ranges(time.x_range(), egui::Rangef::new(lanes_area.top(), area.bottom())));
    let (grid_bar, grid_beat) = (grid_color(true), grid_color(false));
    for bar in first_bar..=last_bar {
        if bar % label_every != 0 {
            continue;
        }
        let x = x_of(meter.bar_start(bar)).round() + 0.5;
        ruler_painter.vline(x, ruler.y_range(), ruler_tick);
        let label = Rect::from_min_max(Pos2::new(x + 3.0, ruler.top()), Pos2::new(x + 40.0, ruler.bottom()));
        if number_shown {
            widgets::text_in(
                &ruler_painter,
                label,
                Align2::LEFT_CENTER,
                &(u64::from(bar) + 1).to_string(),
                theme::mono_font(number_size),
                number_ink,
            );
        }
    }
    // TimelineGrid in the lanes: a line at every step of the grid the control bar's value sets, coarser
    // when zoomed out; bar lines stronger than the lines between them. When the time signature
    // changes, the bars come from the meter instead: a line at every bar and, zoomed in, at
    // every beat.
    // Where the lines are, for the clips to draw them over their bodies too (`paint_clip`).
    let mut grid_xs: Vec<(f32, bool)> = Vec::new();
    if meter.is_constant() {
        let max_lines = (time.width() / MIN_GRID_SPACING).ceil().max(1.0) as usize * 2 + 4;
        for (beat, on_bar) in grid.lines(first_beat, last_beat, max_lines) {
            let x = x_of(beat).round() + 0.5;
            grid_xs.push((x, on_bar));
            let stroke = theme::hairline(if on_bar { grid_bar } else { grid_beat });
            for band in grid_bands.iter().filter(|b| b.span() > 0.0) {
                grid_painter.vline(x, *band, stroke);
            }
        }
    } else {
        for bar in first_bar..=last_bar {
            let start = meter.bar_start(bar);
            let this_bar_beats = meter.position(start).bar_beats;
            let x = x_of(start).round() + 0.5;
            if bar_width >= 6.0 || bar % label_every == 0 {
                grid_xs.push((x, true));
            }
            if state.beat_width >= 10.0 {
                for beat in 1..this_bar_beats.ceil() as u32 {
                    grid_xs.push((x_of(start + f64::from(beat)).round() + 0.5, false));
                }
            }
            for band in grid_bands.iter().filter(|b| b.span() > 0.0) {
                if bar_width >= 6.0 || bar % label_every == 0 {
                    grid_painter.vline(x, *band, theme::hairline(grid_bar));
                }
                if state.beat_width >= 10.0 {
                    for beat in 1..this_bar_beats.ceil() as u32 {
                        let x = x_of(start + f64::from(beat)).round() + 0.5;
                        grid_painter.vline(x, *band, theme::hairline(grid_beat));
                    }
                }
            }
        }
    }
    // The lines again, for what is drawn over the grid in the lanes (a time selection's fill).
    let lane_grid = grid_xs.clone();
    if !state.grid_in_clips {
        grid_xs.clear();
    }
    if let Some(clip) = state.toggle_envelope.take() {
        crate::arrangement::envelope::toggle_editing(ui.ctx(), clip);
    }
    state.clip_grid = std::sync::Arc::new(grid_xs);
    // Tempo and time-signature changes: a line in the accent color and what changes, after
    // room for the bar number.
    // `tempo-mark`: its `color`, line and text.
    let tempo_ink = crate::kit::element::TEMPO_MARK.look().color();
    for mark in timeline.marks.iter().filter(|m| m.beat >= first_beat - 64.0 && m.beat <= last_beat) {
        let x = x_of(mark.beat).round() + 0.5;
        ruler_painter.vline(x, ruler.y_range(), theme::hairline(tempo_ink));
        // After the bar number when the mark is on a numbered bar line, and only where it fits
        // before the next number: in narrow bars it would run over it (the change's line shows
        // what it sets when pointed at).
        let bar = meter.position(mark.beat).bar;
        let numbered =
            number_shown && bar.is_multiple_of(label_every) && (meter.bar_start(bar) - mark.beat).abs() < 1e-6;
        let number_width = if numbered {
            widgets::text_width(ui, &(u64::from(bar) + 1).to_string(), theme::mono_font(number_size)) + 3.0
        } else {
            0.0
        };
        let left = x + 3.0 + number_width + 4.0;
        let next_number = (bar / label_every).saturating_add(1).saturating_mul(label_every);
        let room = x_of(meter.bar_start(next_number)).round() - 2.0;
        let font = theme::mono_font(theme::TEXT_TINY);
        if left + widgets::text_width(ui, &mark.text, font.clone()) > room {
            continue;
        }
        let label = Rect::from_min_max(Pos2::new(left, ruler.top()), Pos2::new(room, ruler.bottom()));
        widgets::text_in(&ruler_painter, label, Align2::LEFT_CENTER, &mark.text, font, tempo_ink);
    }
    let (row_line, band_line) = (line_color("row"), line_color("band"));
    // The lines between the ruler's rows stay in the time area, where the rows are; beside them
    // the header column's corner holds its own controls (#1487 B10). The band under the marker
    // row closes the whole top of the view, as the one over the fixed rows does.
    painter.hline(time.x_range(), ruler.bottom() + 0.5, theme::hairline(row_line));
    painter.rect_filled(loop_row, 0.0, panel_surface());
    painter.hline(time.x_range(), loop_row.bottom() + 0.5, theme::hairline(row_line));
    painter.rect_filled(marker_row, 0.0, panel_surface());
    painter.hline(area.x_range(), marker_row.bottom() + 0.5, theme::hairline(band_line));

    // A click on the ruler moves the play start marker there, on the clip grid (Alt: free); while
    // playing, playback jumps there at the next launch boundary (`docs/spec/arrangement-editing.md`
    // › Play position).
    // The time selection shows along the ruler as well: which span is selected now.
    if let Some(selection) = &state.time_selection {
        let x = |beat: f64| time.left() + beat as f32 * state.beat_width - state.scroll.x;
        let span = egui::Rangef::new(x(selection.start), x(selection.end)).intersection(time.x_range());
        if span.span() > 0.0 {
            // `time-selection[kind="ruler"]`: its band's `color` and its `background-color`.
            let look = crate::kit::element::TIME_SELECTION.attribute("kind", "ruler").look();
            let band = Rect::from_x_y_ranges(span, egui::Rangef::new(ruler.bottom() - 6.0, ruler.bottom()));
            painter.rect_filled(band, 0.0, look.color());
            painter.rect_filled(
                Rect::from_x_y_ranges(span, ruler.y_range()),
                0.0,
                look.background_or(look.color().gamma_multiply(0.18)),
            );
        }
    }
    ruler_response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Ruler"));
    if let Some(pending) = timeline.pending_jump {
        let x = time.left() + pending as f32 * state.beat_width - state.scroll.x;
        if time.x_range().contains(x) {
            // Blinking while it waits, as the Play button does.
            let on = (ui.input(|i| i.time) * 4.0).floor() as i64 % 2 == 0;
            let ink = crate::kit::element::PLAYHEAD.attribute("kind", "pending").look().color();
            let color = if on { ink } else { ink.gamma_multiply(0.4) };
            painter.vline(x, ruler.y_range(), egui::Stroke::new(2.0, color));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(125));
        }
    }
    if let Some(&Gesture::RulerSelect { from, .. }) = state.gesture.get()
        && let Some(pointer) = ui.ctx().pointer_latest_pos()
    {
        let free = ui.input(|i| i.modifiers.alt);
        let raw = f64::from((pointer.x - time.left() + state.scroll.x) / state.beat_width);
        let to = ruler_beat(raw, grid, free);
        let tracks: Vec<TrackId> = timeline.lanes.iter().map(|l| l.track).collect();
        let (start, end) = (from.min(to), from.max(to));
        let shift = ui.input(|i| i.modifiers.shift);
        let selected = state.time_selection.clone();
        let kept = match state.gesture.get_mut() {
            Some(Gesture::RulerSelect { kept, .. }) => kept.get_or_insert_with(|| selected.filter(|_| shift)).clone(),
            _ => None,
        };
        let selection = match kept {
            Some(kept) => Some(kept.gone_on(&tracks, start, end, None)),
            None => (end - start > 1e-6).then_some(TimeSelection { tracks, start, end, row: None }),
        };
        state.set_time_selection(selection);
        if ui.input(|i| !i.pointer.primary_down()) {
            state.gesture.end_if(|g| matches!(g, Gesture::RulerSelect { .. }));
            play_from_selection(state, timeline, actions);
        }
    }
    let beat_at = |x: f32, free: bool, state: &ArrangementViewState| {
        ruler_beat(
            f64::from((x - time.left() + state.scroll.x) / state.beat_width),
            arrangement_grid(state.grid, state.beat_width, bar_beats),
            free,
        )
    };
    // A time-signature change's line on the ruler drags along it to another bar line; it lands
    // on the nearest one, in one undo step (#1259). The line takes clicks too, as the ruler under
    // it would: a click seeks there, and a right-click opens the ruler's menu below, with its
    // Remove item (a handle that only dragged kept the ruler from seeing the right-click).
    let mut handles = Vec::new();
    for mark in timeline.marks.iter().filter(|m| m.beat >= first_beat - 1.0 && m.beat <= last_beat + 1.0) {
        let Some(from) = mark.signature_bar else { continue };
        let x = x_of(mark.beat).round() + 0.5;
        let handle = Rect::from_x_y_ranges(egui::Rangef::new(x - 4.0, x + 4.0), ruler.y_range());
        let shown = u64::from(from) + 1;
        let response = ui
            .interact(handle, Id::unique(("time-signature-change", from)), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text(format!("Time signature {} from bar {shown}: drag to move it", mark.text));
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("Time-signature change at bar {shown}"))
        });
        handles.push(response.clone());
        // Only the primary button: a middle-button pan that reaches the ruler moves nothing.
        let primary = egui::PointerButton::Primary;
        let Some(pointer) =
            ui.ctx().pointer_latest_pos().filter(|_| response.dragged_by(primary) || response.drag_stopped_by(primary))
        else {
            continue;
        };
        let beat = f64::from((pointer.x - time.left() + state.scroll.x) / state.beat_width);
        let (to, _, _) = crate::arrangement::timeline::bar_line_near(&timeline.meter, beat);
        let to = to.max(1);
        if response.drag_stopped_by(primary) {
            if to != from {
                actions.push(Action::new("timeSignature.move", json!({ "bar": shown, "to": u64::from(to) + 1 })));
            }
        } else {
            let line = x_of(timeline.meter.bar_start(to)).round() + 0.5;
            ruler_painter.vline(line, ruler.y_range(), Stroke::new(2.0, crate::kit::element::accent_ink()));
        }
    }
    // A right-click on the ruler or the marker row offers a marker there.
    let row_response = ui.interact(marker_row, Id::unique("arrangement-marker-row"), Sense::click());
    row_response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Markers"));
    let mut fit_song = false;
    // A primary click elsewhere breaks the pair, even when the two rows are only a pixel apart.
    let previous = state.take_row_click(ui);
    for response in [&ruler_response, &row_response].into_iter().chain(handles.iter()) {
        let on_ruler = response.id != row_response.id;
        if on_ruler
            && response.clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let seek = match previous {
                Some(PreviousClick::Earlier(RowClick::Ruler(start))) => {
                    if !timeline.running
                        && let Some(start) = start
                    {
                        fit_song = true;
                        actions.push(Action::new("transport.setStart", json!({ "beats": start })));
                    }
                    None
                }
                Some(PreviousClick::ThisFrame { first, second }) if ruler.contains(first) && ruler.contains(second) => {
                    // No seek has been sent yet, so a stopped fit has nothing to restore.
                    fit_song = !timeline.running;
                    timeline.running.then_some(first)
                }
                _ => {
                    let start = (!timeline.running).then_some(timeline.start_beat);
                    state.row_click = Some((RowClick::Ruler(start), pointer, ui.input(|i| i.time)));
                    Some(pointer)
                }
            };
            if let Some(at) = seek {
                // Seek immediately so the engine can still meet the next launch boundary.
                let beat = beat_at(at.x, ui.input(|i| i.modifiers.alt), state);
                actions.push(Action::new("transport.jump", json!({ "beats": beat })));
            }
        }
        if response.secondary_clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let free = ui.input(|i| i.modifiers.alt);
            state.marker_menu_beat = beat_at(pointer.x, free, state);
            state.signature_menu_beat = f64::from((pointer.x - time.left() + state.scroll.x) / state.beat_width);
        }
        menu::context(response, |ui| {
            if on_ruler && menu::command(ui, menu::icons::FIT, "Show all clips", None, true).clicked() {
                fit_song = true;
                ui.close();
            }
            if menu::command(ui, menu::icons::START, "Add marker here", None, true).clicked() {
                actions.push(Action::new("marker.add", json!({ "beat": state.marker_menu_beat })));
                ui.close();
            }
            // The time signature from the bar line nearest the click (#1259, #1264): the song's
            // at bar 1, a change after it.
            let (bar, current, changed) =
                crate::arrangement::timeline::bar_line_near(&timeline.meter, state.signature_menu_beat);
            let shown = bar.saturating_add(1);
            // At a bar that only inherits its signature, picking that one starts a change there.
            let same = if changed || shown <= 1 { menus::SameSignature::Nothing } else { menus::SameSignature::Set };
            // A click into its field must not close it, as a click on any item of a menu does;
            // its list's picks and Enter close it themselves.
            menu::Entry::new(&format!("Time signature from bar {shown}"))
                .icon(menu::icons::METER)
                .keep_open()
                .submenu(ui, |ui| menus::time_signature_menu(ui, shown, current, same, actions));
            let remove = format!("Remove the time-signature change at bar {shown}");
            if changed && menu::command(ui, menu::icons::DELETE, &remove, None, true).clicked() {
                actions.push(Action::new("timeSignature.delete", json!({ "bar": shown })));
                ui.close();
            }
            // Empty time as long as the time selection, at its start; what comes after moves
            // later (#713).
            if let Some(selection) = state.time_selection.as_ref()
                && menu::command(ui, menu::icons::INSERT_TIME, "Add section", None, true).clicked()
            {
                actions
                    .push(Action::new("range.insertTime", json!({ "start": selection.start, "end": selection.end })));
                ui.close();
            }
            lane_menu::grid_section(ui, state);
        });
    }
    loop_brace(ui, timeline, state, actions, loop_row, &x_of, previous);
    marker_flags(ui, timeline, state, actions, marker_row, &x_of);
    // Back to arrangement, while tracks play launched clips instead of their arrangement
    // clips: it returns every track to its arrangement clips and the lanes light up again.
    // Its icon sits at the ruler's right end, above the tracks it sends back.
    if timeline.overrides {
        let label = "Back to arrangement";
        let side = ruler.height() - 6.0;
        let back = Rect::from_min_size(
            Pos2::new(ruler.right() - 8.0 - side, ruler.center().y - side / 2.0),
            Vec2::splat(side),
        );
        let response = widgets::button_area(ui, back, Id::unique("back-to-arrangement"), label).on_hover_text(label);
        if response.clicked() {
            actions.push(Action::new("launcher.backToArrangement", json!({})));
        }
        let el = crate::kit::element::BUTTON.id("back-to-arrangement").response(&response).enter();
        // A button: its fill a step brighter under the pointer.
        let ink = widgets::hover_face(ui, &painter, back, &el, &response, false, 0.0);
        back_glyph(&painter, back, ink);
    }
    // The marker: a small triangle hanging from the ruler's lower edge.
    let marker_x = x_of(timeline.start_beat).round() + 0.5;
    if (time.left()..=time.right()).contains(&marker_x) {
        let (top, half) = (ruler.bottom() - MARKER.y, MARKER.x / 2.0);
        ruler_painter.add(egui::Shape::convex_polygon(
            vec![Pos2::new(marker_x - half, top), Pos2::new(marker_x + half, top), Pos2::new(marker_x, ruler.bottom())],
            crate::kit::element::START_MARKER.look().color(),
            egui::Stroke::NONE,
        ));
    }

    if fit_song {
        state.beat_width = zoomed(state.fit_beat_width, 1.0, state.fit_beat_width);
        state.scroll.x = 0.0;
        state.zoom_reach = 0.0;
        ui.ctx().request_repaint();
    }
    // Header column top, beside the ruler: right-click moves the headers to the other side.
    let corner = Rect::from_x_y_ranges(headers, egui::Rangef::new(ruler.top(), marker_row.bottom()));
    painter.rect_filled(corner, 0.0, panel_surface());
    let corner_response = ui.interact(corner, Id::unique("arrangement-header-corner"), Sense::click());
    menu::context(&corner_response, |ui| {
        let text = if state.headers_left { "Track headers on the right" } else { "Track headers on the left" };
        if menu::command(
            ui,
            if state.headers_left { menu::icons::PANEL_RIGHT } else { menu::icons::PANEL_LEFT },
            text,
            None,
            true,
        )
        .clicked()
        {
            state.headers_left = !state.headers_left;
            ui.close();
        }
        lane_menu::grid_section(ui, state);
    });
    // A named, shared resize control beside returns and waveform zoom.
    let resize_x =
        if state.headers_left && corner.width() >= 210.0 { corner.right() - 102.0 } else { corner.left() + 6.0 };
    let resize = Rect::from_min_size(Pos2::new(resize_x, corner.top() + 4.0), Vec2::new(96.0, 18.0)).intersect(corner);
    let response = widgets::button_area(ui, resize, Id::unique("arrangement-resize-all"), "Resize all tracks");
    widgets::subtle_dropdown(ui, &painter, resize, &response, "Resize all", panel_surface());
    egui::Popup::menu(&response).show(|ui| {
        for size in TrackSize::ALL {
            let height = f32::from(state.sizes.height(size));
            let selected = timeline.lanes.iter().all(|lane| (state.height(lane) - height).abs() < 0.5);
            if menu::item(ui, size.name(), selected).clicked() {
                state.resize_all(timeline, size);
                ui.ctx().request_repaint();
                ui.close();
            }
        }
    });
    // The waveform zoom, on the corner's lower line: a waveform mark, a slider and its value.
    // Right draws audio clips' waveforms larger, the sound unchanged; a click puts the handle
    // there, the wheel steps it, a double-click puts it back to ×1.
    let zoom_row = {
        let width = 14.0 + 4.0 + WAVEFORM_ZOOM_WIDTH + 4.0 + 34.0;
        let x = if state.headers_left { corner.left() + 6.0 } else { corner.right() - 6.0 - width };
        Rect::from_min_size(Pos2::new(x, corner.bottom() - 18.0), Vec2::new(width, 14.0)).intersect(corner)
    };
    {
        let mark = Rect::from_min_size(zoom_row.min, Vec2::new(14.0, zoom_row.height()));
        let track = Rect::from_min_size(
            Pos2::new(mark.right() + 4.0, zoom_row.top()),
            Vec2::new(WAVEFORM_ZOOM_WIDTH, zoom_row.height()),
        );
        let value = Rect::from_min_max(Pos2::new(track.right() + 4.0, zoom_row.top()), zoom_row.max);
        let span = (WAVEFORM_ZOOM_RANGE.1 / WAVEFORM_ZOOM_RANGE.0).log2();
        let share_of = |zoom: f32| ((zoom / WAVEFORM_ZOOM_RANGE.0).log2() / span).clamp(0.0, 1.0);
        let zoom_at = |x: f32| {
            let share = ((x - track.left()) / track.width()).clamp(0.0, 1.0);
            WAVEFORM_ZOOM_RANGE.0 * 2f32.powf(share * span)
        };
        let response = ui.interact(
            Rect::from_min_max(mark.min, track.max),
            Id::unique("arrangement-waveform-zoom"),
            Sense::click_and_drag(),
        );
        response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(state.waveform_zoom), "Waveform zoom"));
        state.zoom_area = Some(response.rect);
        if response.double_clicked() {
            state.waveform_zoom = 1.0;
        } else if (response.clicked() || response.dragged())
            && let Some(pointer) = response.interact_pointer_pos()
            && pointer.x >= track.left() - 4.0
        {
            state.waveform_zoom = zoom_at(pointer.x);
        }
        if response.hovered() {
            // One step a wheel tick, from the events themselves rather than egui's smoothed scroll.
            let wheel: f32 = ui.input(|i| {
                i.raw
                    .events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                        _ => None,
                    })
                    .sum()
            });
            if wheel != 0.0 {
                state.waveform_zoom = waveform_zoom_step(state.waveform_zoom, if wheel > 0.0 { 1 } else { -1 });
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let response = response.on_hover_text(format!(
            "Waveform zoom ×{:.1}: audio clips drawn larger, the sound unchanged. Drag, click or scroll; double-click for ×1; Ctrl+Alt+Up and Down",
            state.waveform_zoom
        ));
        let hover = widgets::hover(ui, &response);
        // `slider#waveform-zoom`: its `color`, its rail and its handle.
        let el = crate::kit::element::SLIDER.id("waveform-zoom").attribute("kind", "zoom").response(&response).enter();
        let ink = el.hover_fade(hover, crate::kit::element::Look::color);
        // The mark: a small waveform, so the slider says what it zooms.
        let c = mark.center();
        let wave: Vec<Pos2> =
            [(-6.0, 0.0), (-4.0, -2.0), (-2.0, 4.0), (0.0, -5.0), (2.0, 3.0), (4.0, -2.0), (6.0, 0.0)]
                .into_iter()
                .map(|(dx, dy)| Pos2::new(c.x + dx, c.y + dy))
                .collect();
        painter.add(egui::Shape::line(wave, egui::Stroke::new(1.2, ink)));
        // The track, filled up to the handle, and the handle.
        let mid = track.center().y;
        let handle_x = track.left() + track.width() * share_of(state.waveform_zoom);
        painter.line_segment(
            [Pos2::new(track.left(), mid), Pos2::new(track.right(), mid)],
            egui::Stroke::new(2.0, crate::kit::element::SLIDER_RAIL.look().background()),
        );
        painter.line_segment([Pos2::new(track.left(), mid), Pos2::new(handle_x, mid)], egui::Stroke::new(2.0, ink));
        let handle = crate::kit::element::SLIDER_HANDLE.look();
        painter.circle_filled(Pos2::new(handle_x, mid), 4.5, handle.background());
        widgets::text_in(
            &painter,
            value,
            Align2::LEFT_CENTER,
            &format!("×{:.1}", state.waveform_zoom),
            theme::mono_font(theme::TEXT_TINY),
            el.color_or(crate::kit::element::hint_ink()),
        );
    }
    // The project's swing, on the corner's lower line opposite the waveform zoom: every MIDI clip
    // without a swing of its own plays with it (#1221, `docs/spec/swing.md`).
    {
        let font = theme::ui_font(theme::TEXT_TINY);
        let mono = theme::mono_font(theme::TEXT_TINY);
        let name_width = widgets::text_width(ui, "Swing", font.clone());
        let width = name_width + 4.0 + SWING_WIDTH + 4.0 + 30.0;
        let x = if state.headers_left { corner.right() - 6.0 - width } else { corner.left() + 6.0 };
        let row = Rect::from_min_size(Pos2::new(x, corner.bottom() - 18.0), Vec2::new(width, 14.0));
        if corner.contains_rect(row) && !row.intersects(zoom_row) {
            let name = Rect::from_min_size(row.min, Vec2::new(name_width, row.height()));
            let slider =
                Rect::from_min_size(Pos2::new(name.right() + 4.0, row.top()), Vec2::new(SWING_WIDTH, row.height()));
            let value = Rect::from_min_max(Pos2::new(slider.right() + 4.0, row.top()), row.max);
            let label = crate::kit::element::LABEL.look();
            widgets::text_in(
                &painter,
                name,
                Align2::LEFT_CENTER,
                "Swing",
                font,
                label.color_or(crate::kit::element::caption_ink()),
            );
            let percent = (timeline.swing * 100.0).round();
            let id = Id::unique("arrangement-swing");
            if let Some((amount, dragged)) =
                widgets::percent_slider(ui, &painter, slider, id, "Global swing", percent, true)
            {
                // The frames of one drag are one gesture, one undo step.
                let mut params = serde_json::json!({ "amount": amount });
                if dragged {
                    params["gesture"] = crate::interaction::commands::gesture("arrangement-swing");
                }
                actions.push(Action::new("transport.setSwing", params));
            }
            let ink = label.color_or(crate::kit::element::value_ink());
            widgets::text_in(&painter, value, Align2::RIGHT_CENTER, &format!("{percent} %"), mono, ink);
        }
    }
    // The return tracks' rows along the bottom and the buses' under the tracks go and come back
    // with a button each here, side by side.
    let headers_left = state.headers_left;
    let mut button_x = if headers_left { corner.left() + 6.0 } else { corner.right() - 6.0 };
    let has_buses = timeline.lanes.iter().any(|l| l.kind == ColumnKind::Bus);
    let button_width = |ui: &Ui, label: &str| widgets::text_width(ui, label, theme::ui_font(theme::TEXT_SMALL)) + 12.0;
    // Beside the track sizes on the corner's top line where both fit, else on the line under it.
    let both = if has_returns && has_buses { button_width(ui, "Show buses") + 4.0 } else { 0.0 };
    let button_y = corner.top() + if corner.width() < 210.0 + both { 24.0 } else { 4.0 };
    let mut corner_button = |ui: &mut Ui, name: &str, kind: &str, label: &str| {
        let font = theme::ui_font(theme::TEXT_SMALL);
        let width = button_width(ui, label);
        let x = if headers_left { button_x } else { button_x - width };
        button_x = if headers_left { x + width + 4.0 } else { x - 4.0 };
        let button = Rect::from_min_size(Pos2::new(x, button_y), Vec2::new(width, 18.0)).intersect(corner);
        let response = widgets::button_area(ui, button, Id::unique(("arrangement-corner", name)), label);
        let hover = widgets::hover(ui, &response);
        let el = crate::kit::element::BUTTON.id(name).attribute("kind", kind).response(&response).enter();
        let fill = el.hover_fade(hover, crate::kit::element::Look::background);
        widgets::button_surface(&painter, button, &el, &response, false, fill, 2.0);
        widgets::text_in(&painter, button, Align2::CENTER_CENTER, label, font, el.color());
        response.clicked()
    };
    if has_returns && focus.is_none() {
        let label = if state.returns_hidden { "Show FX tracks" } else { "Hide FX tracks" };
        if corner_button(ui, "returns-toggle", "returns", label) {
            state.returns_hidden = !state.returns_hidden;
        }
    }
    if has_buses && focus.is_none() {
        let label = if state.buses_hidden { "Show buses" } else { "Hide buses" };
        if corner_button(ui, "buses-toggle", "buses", label) {
            state.buses_hidden = !state.buses_hidden;
        }
    }
    let edge_x = if state.headers_left { headers.max + 0.5 } else { headers.min - 0.5 };
    painter.vline(edge_x, area.y_range(), theme::hairline(band_line));

    // Where every lane is this frame, so a dragged clip can find the lane under the pointer.
    let mut rows = Vec::new();
    let mut y = lanes_area.top() - state.scroll.y;
    for shown in &drawn {
        let Some(lane) = timeline.lanes.get(shown.lane) else { continue };
        let height = state.height(lane);
        let lane_time = Rect::from_x_y_ranges(time.x_range(), egui::Rangef::new(y, y + height));
        let clips = timeline.lanes.get(shown.clips).map_or(lane.track, |l| l.track);
        let next = y + height + 1.0 + state.below(lane.track, timeline);
        let span = egui::Rangef::new(y, next);
        let folded = shown.folded.then(|| (shown.lane, shown.covered().len() - 1));
        rows.push(Row {
            track: lane.track,
            clips,
            time: lane_time,
            clip: lane_time.intersect(lanes_area),
            span,
            folded,
        });
        y = next;
    }
    // Where the lanes end, scrolled as they are: how far a drag past the bottom may scroll.
    let lanes_end = y;
    let mut y = returns_area.top() - state.returns_scroll;
    for lane in &returns {
        let height = state.return_height(lane.track);
        let lane_time = Rect::from_x_y_ranges(time.x_range(), egui::Rangef::new(y, y + height));
        let next = y + height + 1.0 + state.below(lane.track, timeline);
        let span = egui::Rangef::new(y, next);
        rows.push(Row {
            track: lane.track,
            clips: lane.track,
            time: lane_time,
            clip: lane_time.intersect(returns_area),
            span,
            folded: None,
        });
        y = next;
    }
    let row_of = |track: TrackId| rows.iter().find(|r| r.track == track).copied();
    let row_of_clips = |track: TrackId| rows.iter().find(|r| r.clips == track).copied();
    let lane_at = |pos: Pos2| rows.iter().find(|r| r.clip.y_range().contains(pos.y)).map(|r| r.clips);

    // Group tracks a track can play into.
    let groups: Vec<(TrackId, String)> =
        timeline.lanes.iter().filter(|l| l.kind == ColumnKind::Group).map(|l| (l.track, l.name.clone())).collect();
    let deepest = timeline.lanes.iter().map(|l| l.depth).max().unwrap_or(0);

    // The clips and the tracks in the order the view draws them: what a Shift-click takes its run
    // of clips or of tracks from.
    let mut clip_order: Vec<ClipSpot> = Vec::new();
    let mut track_order: Vec<TrackId> = Vec::new();
    for (row, shown) in drawn.iter().enumerate() {
        if let Some(lane) = timeline.lanes.get(shown.lane) {
            track_order.push(lane.track);
        }
        let Some(clips_lane) = timeline.lanes.get(shown.clips) else { continue };
        clip_order.extend(clips_lane.clips.iter().map(|clip| ClipSpot {
            key: (clips_lane.track, clip.id),
            row: spot_row(row, clip.row),
            start: clip.start,
            end: clip.start + clip.length,
        }));
    }

    // Lanes.
    state.automation.follow_clip(state.selected_clip());
    let geometry = automation::Geometry {
        time: time.x_range(),
        headers,
        visible: lanes_area,
        scroll_x: state.scroll.x,
        beat_width: state.beat_width,
        grid: arrangement_grid(state.grid, state.beat_width, bar_beats),
    };
    let lanes_painter = painter.with_clip_rect(lanes_area);
    // A drop drawn last frame on its new track has been moved by now.
    state.landing = None;
    // The clock is read-only. Pressing it leaves the take headers picked for Delete.
    let (take_press, press_at) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.latest_pos()));
    if take_press
        && !press_at.is_some_and(|p| {
            elapsed_strip.is_some_and(|strip| strip.contains(p)) || state.take_headers.iter().any(|h| h.contains(p))
        })
    {
        state.take_lanes_picked.clear();
    }
    state.take_headers.clear();
    let mut ghost = None;
    let mut rows_seen: Vec<(TrackId, Rect)> = Vec::new();
    let mut clip_rects: Vec<((TrackId, ClipId), Rect)> = Vec::new();
    // The line under each track's lane, `separator[kind="lane"]`: a bar line's color by default.
    let lane_line = crate::kit::element::SEPARATOR.attribute("kind", "lane").look().own_color_or(grid_bar);
    for shown in &drawn {
        let Some(lane) = timeline.lanes.get(shown.lane) else { continue };
        // A folded group's row draws the clips of the track it stands in for, and that track's
        // color with them, while its header stays the group's.
        let Some(clips_lane) = timeline.lanes.get(shown.clips) else { continue };
        let Some(row) = row_of(lane.track) else { continue };
        let lane_rect = Rect::from_x_y_ranges(area.x_range(), row.time.y_range());
        let below = state.below(lane.track, timeline);
        if lane_rect.bottom() + below < lanes_area.top() || lane_rect.top() > lanes_area.bottom() {
            continue;
        }
        // The row's `track-lane`, the track its header shows (a folded group's, whose row draws
        // the clips of the track it stands in for, each with its own `[color]`): its clips are
        // entered inside it, and a theme may give it a background, painted here over the grid
        // lines.
        let lane_id = format!("track-{}", lane.track.0);
        // With the lane as it is when the piano roll does not edit it, for what `[checked]` changes.
        let (lane_el, plain_lane) = crate::kit::element::TRACK_LANE
            .id(&lane_id)
            .color(rgb(lane.color))
            .attr(crate::kit::element::Selected, state.selected_tracks.contains(&lane.track))
            .attr(crate::kit::element::Muted, lane.mute)
            .enter_against_plain(crate::kit::element::Checked, focus == Some(lane.track));
        lane_el.paint(&lanes_painter, row.clip.intersect(lanes_area));
        // A selected track's lane, tinted with `track-lane[selected]`'s background. A theme's own
        // rule for it is painted above with the lane; the base sheet's light tint of the selection
        // color is not (a base rule's background is the element's computed value, which the
        // view paints itself), so it is painted here. Not on the lane the piano roll edits, which
        // keeps its own highlight, and not while time is selected: the painted area is the
        // selection then, as it is for the edit keys (#1199), so it alone shows.
        if state.selected_tracks.contains(&lane.track)
            && focus != Some(lane.track)
            && state.time_selection.is_none()
            && let Some(style) = lane_el.style()
            && !style.authored.background
            && style.background.a() > 0
        {
            lanes_painter.rect_filled(row.clip.intersect(lanes_area), 0.0, style.background);
        }
        // The time selection over this track's whole row, in the selection color under its clips
        // (the clips light the stretch of their bodies under it), so the grid shows through it.
        if let Some(selection) =
            state.time_selection.as_ref().filter(|s| s.row.is_none() && s.tracks.contains(&clips_lane.track))
            && let Some(fill) = crate::kit::selection::fill(&lane_el)
        {
            let span = egui::Rangef::new(x_of(selection.start), x_of(selection.end)).intersection(time.x_range());
            if span.span() > 0.0 {
                let lit = Rect::from_x_y_ranges(span, row.clip.y_range()).intersect(lanes_area);
                lanes_painter.rect_filled(lit, 0.0, fill.gamma_multiply(0.85));
                // The grid stays in sight over the fill, in lines that read on it.
                grid_over(&lanes_painter, lit, &lane_grid, fill);
            }
        }
        state.in_lane = true;
        // A click on an empty spot of a lane clears the clip selection (arrangement-editing ›
        // Selecting clips). A double-click on an empty spot of a lane that holds clips makes a
        // one-bar clip there in the grid cell under the pointer (Alt: where the pointer is) — MIDI
        // on a notes track, audio on one that plays audio. The clips are laid over it, so a
        // click or a double-click on one is the clip's.
        let body = ui.interact(
            row.clip.intersect(lanes_area),
            Id::unique(("arrangement-lane", lane.track.0)),
            Sense::click_and_drag(),
        );
        // A folded group's row stands for the track whose clips it shows.
        rows_seen.push((clips_lane.track, row.clip));
        // A drag from an empty spot (#649): from the lane's upper half it paints a time selection
        // over the tracks it crosses, from the lower half it draws a rectangle that picks whole
        // clips (with Ctrl+drag selecting time, Ctrl paints instead).
        // The Draw tool's drag makes a clip as long as itself (#991).
        let drawing = state.tool == ArrangementTool::Draw && (lane.notes || lane.plays_audio);
        let grid_now = arrangement_grid(state.grid, state.beat_width, bar_beats);
        let beat_at = |x: f32, free: bool| {
            grid_now.place(f64::from((x - time.left() + state.scroll.x) / state.beat_width), free, true)
        };
        // Shift goes on from a time selection, wherever the drag begins and whatever the tool.
        let goes_on = ui.input(|i| i.modifiers.shift) && state.time_selection.is_some();
        if drawing
            && !goes_on
            && body.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            state.gesture.begin(Gesture::Draw((clips_lane.track, beat_at(origin.x, ui.input(|i| i.modifiers.alt)))));
        } else if body.drag_started_by(egui::PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let paints_time = state.tool == ArrangementTool::Range
                || goes_on
                || if state.time_select_ctrl {
                    ui.input(|i| i.modifiers.command)
                } else {
                    origin.y < row.time.center().y
                };
            state.gesture.begin(Gesture::Marquee(Marquee::new(origin, state.scroll, paints_time, None)));
        }
        if let Some((track, from)) = state.gesture.draw().copied().filter(|d| d.0 == clips_lane.track)
            && let Some(pointer) = ui.ctx().pointer_latest_pos()
        {
            let to = beat_at(pointer.x, ui.input(|i| i.modifiers.alt));
            let (start, end) = (from.min(to), from.max(to));
            let shown = Rect::from_x_y_ranges(
                egui::Rangef::new(
                    time.left() + start as f32 * state.beat_width - state.scroll.x,
                    time.left() + end as f32 * state.beat_width - state.scroll.x,
                ),
                row.time.y_range(),
            );
            // `time-selection[kind="draw"]`: the clip the Draw tool's drag will make.
            let look = crate::kit::element::TIME_SELECTION.attribute("kind", "draw").look();
            lanes_painter.rect_filled(shown, 0.0, look.background_or(look.color().gamma_multiply(0.25)));
            let edge = look.color();
            lanes_painter.rect_stroke(shown, 0.0, Stroke::new(1.0, edge), StrokeKind::Inside);
            if body.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                state.gesture.end_draw(|_| true);
                if end - start > 1e-6 {
                    let stack = if lane.notes { state.stack_midi } else { state.stack_audio };
                    let params = json!({ "track": track.0, "start": start, "length": end - start, "stack": stack });
                    actions.push(Action::new("clip.create", params));
                }
            }
        }
        if !state.time_select_ctrl
            && state.gesture.marquee().is_none()
            && body.hover_pos().is_some_and(|p| p.y < row.time.center().y)
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if body.secondary_clicked()
            && let Some(pointer) = body.interact_pointer_pos()
        {
            // On the grid cell under the pointer, as a double-click makes a clip (Alt: free).
            let raw = f64::from((pointer.x - time.left() + state.scroll.x) / state.beat_width);
            let grid = arrangement_grid(state.grid, state.beat_width, bar_beats);
            state.menu_beat = Some(grid.place(raw, ui.input(|i| i.modifiers.alt), true));
        }
        menu::context(&body, |ui| {
            let has_takes = timeline.takes.iter().any(|t| t.track == clips_lane.track);
            empty_lane_menu(ui, clips_lane.track, clips_lane.notes, has_takes, state, actions);
        });
        body.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Lane {}", lane.name)));
        if body.clicked() {
            // With an editor pulled to the top the clip stays its: the view would otherwise go
            // back to every track under the pointer, mid-click.
            if focus.is_none() {
                state.clear_selected_clip();
                // The track whose lane was clicked is selected and its devices show (#950).
                state.selected_tracks = vec![clips_lane.track];
                state.devices_clicked = true;
            }
            state.time_selection = None;
            state.clear_take_selection();
            // A click in a lane gives the edit keys back to the lanes, editor or not (#1199).
            state.track_focus = false;
            // The click also moves the play start marker there, on the clip grid (Alt: free);
            // while playing, playback goes on where it is and the next start begins there (#657).
            if let Some(pointer) = body.interact_pointer_pos() {
                let free = ui.input(|i| i.modifiers.alt);
                let raw = f64::from((pointer.x - time.left() + state.scroll.x) / state.beat_width);
                let beat = ruler_beat(raw, grid, free);
                state.insert = Some((clips_lane.track, beat));
                actions.push(Action::new("transport.setStart", json!({ "beats": beat })));
            }
        }
        if (lane.notes || lane.plays_audio)
            && !state.double_click_does_nothing
            && body.double_clicked()
            && let Some(pointer) = body.interact_pointer_pos()
        {
            let raw = f64::from((pointer.x - time.left() + state.scroll.x) / state.beat_width);
            let grid = arrangement_grid(state.grid, state.beat_width, bar_beats);
            let start = grid.place(raw, ui.input(|i| i.modifiers.alt), true);
            // The clip's kind follows the track, notes first, as the command decides it, and the
            // stacking setting follows.
            let stack = if lane.notes { state.stack_midi } else { state.stack_audio };
            let params = json!({ "track": lane.track.0, "start": start, "stack": stack });
            actions.push(Action::new("clip.create", params));
        }
        // The track the piano roll edits, alone in the view: lit, so it is clear which it is.
        // It is `track-lane[checked]`: a background or border color the sheet gives that state
        // replaces the light or the edge; one it gives every lane does not.
        if let Some(plain) = &plain_lane {
            let lit = lane_el.look();
            // It lights the lane over what is painted there, so it blends and never makes it see-through.
            if lit.unlike(plain, crate::kit::element::Paint::Background, Color32::TRANSPARENT) == Color32::TRANSPARENT {
                lanes_painter.rect_filled(row.time, 0.0, lit.background());
            }
            let edge = Rect::from_min_size(row.time.min, Vec2::new(2.0, row.time.height()));
            lanes_painter.rect_filled(edge, 0.0, lit.border());
        }
        // A folded group's lane: every track inside it, a thin row each with its clips in their
        // colors, so it shows how much is in there and where.
        if shown.folded {
            let inside = inside_lanes(&timeline.lanes, shown.lane);
            let tracks: Vec<&Lane> =
                timeline.lanes.iter().skip(shown.lane + 1).take(inside).filter(|l| !l.clips.is_empty()).collect();
            let count = tracks.len().max(1);
            for (index, inner) in tracks.iter().enumerate() {
                let band = sub_row(row.time, index, count).shrink2(Vec2::new(0.0, 0.5));
                for clip in inner.clips.iter().filter(|c| c.start + c.length >= first_beat && c.start <= last_beat) {
                    let span =
                        egui::Rangef::new(x_of(clip.start), x_of(clip.start + clip.length).max(x_of(clip.start) + 1.0));
                    let mark = Rect::from_x_y_ranges(span, band.y_range()).intersect(lanes_area);
                    if mark.is_positive() {
                        lanes_painter.rect_filled(mark, 1.0, rgb(clip.color));
                    }
                }
            }
        }
        // A lane its stacked clips split into rows: a line between the rows along the whole lane,
        // empty stretches too, so each row reads as one.
        let rows = if shown.folded { 1 } else { clips_lane.clips.iter().map(|c| c.rows).max().unwrap_or(1) };
        for below in 1..rows {
            let y = sub_row(row.time, below, rows).top() - 0.5;
            lanes_painter.hline(row.time.x_range(), y, theme::hairline(row_line));
        }
        for clip in clips_lane.clips.iter().filter(|_| !shown.folded) {
            let span = egui::Rangef::new(x_of(clip.start), x_of(clip.start + clip.length));
            // A stacked clip is hit only in its own row, as it is drawn.
            let space = if clip.rows > 1 { sub_row(row.time, clip.row, clip.rows) } else { row.time };
            clip_rects.push(((clips_lane.track, clip.id), Rect::from_x_y_ranges(span, space.y_range())));
            if clip.start + clip.length >= first_beat && clip.start <= last_beat {
                let found = clip_box(
                    ui,
                    &painter,
                    row,
                    clips_lane,
                    clip,
                    &x_of,
                    bar_beats,
                    &lane_at,
                    timeline,
                    &clip_order,
                    state,
                    actions,
                );
                ghost = ghost.or(found);
            }
        }
        for &(track, start, end) in &timeline.recording_spans {
            if track == clips_lane.track {
                let rect = Rect::from_min_max(
                    Pos2::new(x_of(start), row.time.top()),
                    Pos2::new(x_of(end).max(x_of(start) + 2.0), row.time.bottom()),
                )
                .intersect(row.time);
                if rect.is_positive() {
                    // `clip[recording]`: the take being recorded, before it is a clip.
                    let look = crate::kit::element::CLIP.attr(crate::kit::element::Recording, true).look();
                    lanes_painter.rect_filled(rect, 0.0, look.background_or(look.border().gamma_multiply(0.35)));
                    let edge = theme::hairline(look.border());
                    lanes_painter.rect_stroke(rect, 0.0, edge, egui::StrokeKind::Inside);
                    widgets::text_in(
                        &lanes_painter,
                        rect.shrink(3.0),
                        Align2::LEFT_TOP,
                        "Recording…",
                        theme::ui_font(theme::TEXT_SMALL),
                        look.color(),
                    );
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            }
        }
        // The insert marker: where a click in this lane put the play start, while it is there.
        if let Some((track, beat)) = state.insert
            && track == clips_lane.track
            && (timeline.start_beat - beat).abs() < 1e-6
        {
            let x = x_of(beat).round() + 0.5;
            // In the timeline only: never over the track headers beside it (#1197).
            if time.x_range().contains(x) {
                let ink = crate::kit::element::START_MARKER.attribute("kind", "insert").look().color();
                lanes_painter.vline(x, row.time.y_range(), egui::Stroke::new(1.0, ink));
            }
        }
        // The row's scope ends with its clips: a theme's `overflow: hidden` on it must not cut the
        // header, the take lanes or the automation lanes, which are not inside it.
        drop(lane_el);
        state.in_lane = false;
        let header = Rect::from_x_y_ranges(headers, row.time.y_range());
        let nest = Nest { places: &places, groups: &groups, deepest };
        let order = HeaderOrder { children: shown.children, tracks: &track_order };
        track_header(
            ui,
            &lanes_painter,
            header,
            lanes_area,
            lane,
            lane.number,
            &nest,
            &order,
            timeline,
            state,
            actions,
        );
        // The track plays launched clips instead of its arrangement clips: the lane dims
        // until Back to arrangement returns it.
        if lane.overrides {
            lanes_painter.rect_filled(lane_rect, 0.0, window_surface().gamma_multiply(0.45));
        }
        // A take lane is soloed: the track's own clips are not heard, so they gray (#989).
        if state.take_solo.is_some_and(|(t, _)| t == lane.track) {
            lanes_painter.rect_filled(lane_rect, 0.0, window_surface().gamma_multiply(0.6));
        }
        lanes_painter.hline(area.x_range(), lane_rect.bottom() + 0.5, theme::hairline(lane_line));
        // The track's take lanes, under it, then its automation lanes.
        let takes =
            TakeLanes { time: time.x_range(), headers, top: lane_rect.bottom() + 1.0, visible: lanes_area, bar_beats };
        take_lanes(ui, &lanes_painter, &takes, lane, timeline, state, &x_of, actions);
        let lanes = automation::TrackLanes {
            track: lane.track,
            name: &lane.name,
            color: lane.color,
            top: lane_rect.bottom() + 1.0 + state.takes_height(lane.track, timeline),
        };
        automation::show(
            ui,
            &lanes_painter,
            &geometry,
            &lanes,
            &timeline.automation,
            &mut state.automation,
            &mut state.gesture,
            actions,
        );
    }
    if state.automation.selected_points().is_some() {
        state.clear_selected_clip();
    }
    // The time selection, lit over its tracks' lanes.
    if let Some(selection) = &state.time_selection {
        // `time-selection`: its `background-color` over the lanes, its `color` at its edges.
        let look = crate::kit::element::TIME_SELECTION.look();
        let (lit_fill, edge_ink) = (look.background_or(look.color().gamma_multiply(0.38)), look.color());
        // Within the timeline: the track headers beside it are not lit.
        let span = egui::Rangef::new(x_of(selection.start), x_of(selection.end)).intersection(time.x_range());
        for (at, (track, row)) in rows_seen.iter().enumerate().filter(|(_, (t, _))| selection.tracks.contains(t)) {
            if span.span() <= 0.0 {
                break;
            }
            // Plainly over the clips too: the accent, and a line at each edge; in one row of a
            // stack, over that row. The track's take and automation lanes under it are lit too:
            // their automation goes with the clips (#916).
            let under = state.below(*track, timeline);
            // Over the line to the next track when that one is selected too: one area, no gaps.
            let joined = rows_seen.get(at + 1).is_some_and(|(next, _)| selection.tracks.contains(next));
            let band = match selection.row {
                Some((at, of)) => sub_row(*row, at, of).y_range(),
                None => egui::Rangef::new(row.top(), row.bottom() + under + if joined { 1.0 } else { 0.0 }),
            };
            let lit = Rect::from_x_y_ranges(span, band);
            // With a selection color, the track's row is lit under its clips (above); only the
            // take and automation lanes under it are lit here.
            if selection.row.is_none()
                && crate::kit::selection::look().mode != crate::kit::selection::SelectionColor::Own
            {
                let below = Rect::from_x_y_ranges(span, egui::Rangef::new(row.bottom(), band.max));
                if below.height() > 0.0 {
                    lanes_painter.rect_filled(below, 0.0, lit_fill);
                }
            } else {
                lanes_painter.rect_filled(lit, 0.0, lit_fill);
            }
            let edge = egui::Stroke::new(1.5, edge_ink);
            lanes_painter.vline(lit.left(), lit.y_range(), edge);
            lanes_painter.vline(lit.right(), lit.y_range(), edge);
        }
    }
    // A range painted on automation lanes and dragged out of its track's lanes, onto the clips
    // or another track, goes on as a time selection over the tracks it crosses (#1322).
    if let Some(origin) = state.automation.take_time_from() {
        state.gesture.begin(Gesture::Marquee(Marquee::new(origin, state.scroll, true, None)));
    }
    let scroll = state.scroll;
    if let Some(marquee) = state.gesture.marquee_mut() {
        marquee.origin += marquee.scroll - scroll;
        marquee.scroll = scroll;
    }
    // The selection rectangle: the clips it touches are selected when the button goes up, and
    // the span it covers becomes the time selection. It reaches the clips out of view too: every
    // lane's row is known, drawn or not.
    if let Some(Marquee { origin, time: paints_time, row: started_in, .. }) = state.gesture.marquee().cloned()
        && let Some(now) = ui.ctx().pointer_latest_pos()
    {
        let whole = Rect::from_two_pos(origin, now);
        let rect = whole.intersect(lanes_area).intersect(time);
        let done = ui.input(|i| !i.pointer.primary_down());
        if paints_time {
            // Painting time: the selection follows the pointer, on the grid (Alt: free), over the
            // tracks the drag crosses; the clips' selection is left alone.
            let grid = arrangement_grid(state.grid, state.beat_width, bar_beats);
            let free = ui.input(|i| i.modifiers.alt);
            let beat_of =
                |x: f32| grid.place(f64::from((x - time.left() + state.scroll.x) / state.beat_width), free, false);
            // Over a track's row or the take and automation lanes under it; over a folded
            // group's row, on every track inside it, as the row shows them all.
            let tracks: Vec<TrackId> = rows
                .iter()
                .filter(|r| r.span.intersects(whole.y_range()))
                .flat_map(|r| row_tracks(r, &timeline.lanes))
                .collect();
            let (start, end) = (beat_of(rect.left()), beat_of(rect.right()));
            // Begun in a row of a stack and kept to its track: that row alone.
            let row = started_in.filter(|(track, _, _)| tracks == [*track]).map(|(_, row, rows)| (row, rows));
            let shift = ui.input(|i| i.modifiers.shift);
            let selected = state.time_selection.clone();
            let kept = match state.gesture.marquee_mut() {
                Some(marquee) => marquee.kept.get_or_insert_with(|| selected.filter(|_| shift)).clone(),
                None => None,
            };
            state.time_selection = match kept {
                Some(kept) => Some(kept.gone_on(&tracks, start, end, row)),
                None => (end - start > 1e-6 && !tracks.is_empty()).then_some(TimeSelection { tracks, start, end, row }),
            };
            // The edit keys act on the painted time, not on tracks a header click picked (#1199).
            state.track_focus = false;
            if done {
                state.gesture.end_marquee(|_| true);
                if state.time_selection.is_some() {
                    state.selected.clear();
                    state.anchor = None;
                }
                play_from_selection(state, timeline, actions);
            }
        } else {
            // A rectangle that picks the clips it touches, whole.
            // `marquee`: the rectangle that picks clips.
            let look = crate::kit::element::MARQUEE.look();
            lanes_painter.rect_filled(rect, 0.0, look.background_or(look.color().gamma_multiply(0.12)));
            let edge = theme::hairline(look.color());
            lanes_painter.rect_stroke(rect, 0.0, edge, egui::StrokeKind::Inside);
            if done {
                state.gesture.end_marquee(|_| true);
                state.time_selection = None;
                let picked: Vec<(TrackId, ClipId)> =
                    rows.iter().flat_map(|row| row_picks(row, &timeline.lanes, whole, &x_of)).collect();
                if picked.is_empty() {
                    state.selected.clear();
                    state.anchor = None;
                    // Over no clip, the automation points it covers on the lanes under the
                    // tracks are picked (#916); clips picked take their automation along anyway.
                    state.automation.select_inside(whole);
                } else {
                    state.select_clips(picked);
                }
            }
        }
    }

    // A selection rectangle dragged past the lanes' edge scrolls them, the faster the further
    // past (#691); its start moves with the lanes, so it still starts where the drag did.
    if state.gesture.marquee().is_some()
        && let Some(now) = ui.ctx().pointer_latest_pos()
    {
        let past = |value: f32, low: f32, high: f32| {
            if value < low {
                -((low - value) / 2.0).clamp(2.0, 30.0)
            } else if value > high {
                ((value - high) / 2.0).clamp(2.0, 30.0)
            } else {
                0.0
            }
        };
        let (dx, dy) = (past(now.x, time.left(), time.right()), past(now.y, lanes_area.top(), lanes_area.bottom()));
        if dx != 0.0 || dy != 0.0 {
            let most_y =
                (lanes_end + ROOM_BELOW_TRACKS - lanes_area.top() + state.scroll.y - lanes_area.height()).max(0.0);
            state.scroll.x = (state.scroll.x + dx).max(0.0);
            state.scroll.y = (state.scroll.y + dy).clamp(0.0, most_y);
            ui.ctx().request_repaint();
        }
    }
    // The same three drop zones work for open and folded containers.
    let tracks: Vec<&Lane> =
        drawn.iter().filter_map(|d| timeline.lanes.get(d.lane)).chain(returns.iter().copied()).collect();
    let target_of = |y: f32| {
        // A row scrolled under the fixed ones is not where the pointer is.
        let lane = tracks.iter().find(|l| row_of(l.track).is_some_and(|r| r.clip.y_range().contains(y)))?;
        let row = row_of(lane.track)?;
        let fraction = (y - row.time.top()) / row.time.height().max(1.0);
        Some((*lane, nesting::Placement::at(fraction, lane.kind == ColumnKind::Group)))
    };
    // Under the last row is after the tracks, and over Main the FX tracks' place at the bottom.
    let end_of = |dragged: &[TrackId], y: f32| {
        let end = nesting::end_drop(&places, dragged, y >= fixed.top());
        end.filter(|_| target_of(y).is_none() && y > lanes_end.min(fixed.top()))
    };
    if let Some(dragged) = state.gesture.track()
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
        && let Some(end) = end_of(&dragged.tracks, pointer.y)
    {
        let ink = crate::kit::element::DROP_TARGET.attribute("kind", "insert").look().color();
        let main = state.main_height + state.automation.height(TrackId::MAIN, &timeline.automation);
        let y = if end.edge { fixed.bottom() - main - 1.0 } else { lanes_end.min(fixed.top() - 1.0) };
        painter.hline(area.x_range(), y, egui::Stroke::new(2.0, ink));
    }
    if let Some(dragged) = state.gesture.track()
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
        && let Some((lane, placement)) = target_of(pointer.y)
        && nesting::drop_action(&places, &dragged.tracks, lane.track, placement).is_some()
        && let Some(row) = row_of(lane.track)
    {
        let painter = painter.with_clip_rect(if lane.docked { fixed.expand(1.0) } else { lanes_area });
        if placement == nesting::Placement::Inside {
            let ink = crate::kit::element::DROP_TARGET.attribute("kind", "area").look().color();
            let target = Rect::from_x_y_ranges(area.x_range(), row.time.y_range());
            painter.rect_stroke(target.shrink(1.0), 0.0, egui::Stroke::new(2.0, ink), egui::StrokeKind::Inside);
        } else {
            let y = if placement == nesting::Placement::After {
                track_drop_after(&row, &rows, &timeline.lanes)
            } else {
                row.time.top() - 0.5
            };
            let ink = crate::kit::element::DROP_TARGET.attribute("kind", "insert").look().color();
            painter.hline(area.x_range(), y, egui::Stroke::new(2.0, ink));
        }
    }
    if let Some((dragged, y)) = state.track_drop.take() {
        let onto = target_of(y);
        let over = onto.and_then(|(lane, at)| nesting::drop_action(&places, &dragged.tracks, lane.track, at));
        actions.extend(over.or_else(|| end_of(&dragged.tracks, y).map(|end| end.action)));
    }

    // Fixed rows: return tracks, then the main track, each a name and a volume.
    painter.hline(area.x_range(), fixed.top() - 0.5, theme::hairline(band_line));
    let fixed_painter = painter.with_clip_rect(fixed);
    let returns_painter = painter.with_clip_rect(returns_area);
    for lane in &returns {
        let Some(row) = row_of(lane.track) else { continue };
        for clip in &lane.clips {
            if clip.start + clip.length >= first_beat && clip.start <= last_beat {
                let found = clip_box(
                    ui,
                    &painter,
                    row,
                    lane,
                    clip,
                    &x_of,
                    bar_beats,
                    &lane_at,
                    timeline,
                    &clip_order,
                    state,
                    actions,
                );
                ghost = ghost.or(found);
            }
        }
        // A return's header is a track's: volume and pan, mute, solo, its menu, its height.
        let header = Rect::from_x_y_ranges(headers, row.time.y_range());
        let nest = Nest { places: &places, groups: &groups, deepest };
        let order = HeaderOrder { children: 0, tracks: &[] };
        track_header(ui, &returns_painter, header, returns_area, lane, 0, &nest, &order, timeline, state, actions);
        // Its automation lanes, under it, as a track's.
        let returns_geometry = automation::Geometry { visible: returns_area, ..geometry };
        let lanes = automation::TrackLanes {
            track: lane.track,
            name: &lane.name,
            color: lane.color,
            top: row.time.bottom() + 1.0,
        };
        automation::show(
            ui,
            &returns_painter,
            &returns_geometry,
            &lanes,
            &timeline.automation,
            &mut state.automation,
            &mut state.gesture,
            actions,
        );
        returns_painter.hline(area.x_range(), row.time.bottom() + 0.5, theme::hairline(row_line));
    }
    if let Some(db) = main_volume_db {
        // Main's lanes under its row, as a track's (#687): the row sits above them.
        let main_lanes = state.automation.height(TrackId::MAIN, &timeline.automation);
        let y = fixed.bottom() - main_lanes - state.main_height;
        let header = Rect::from_x_y_ranges(headers, egui::Rangef::new(y, y + state.main_height));
        // A click on Main's header selects it, so the detail area shows its devices (#687); a
        // double-click also opens a hidden detail area on them, as a track's header does (#1800).
        let selected = state.selected_tracks.first() == Some(&TrackId::MAIN);
        let response = ui.interact(header.intersect(fixed), Id::unique("arrangement-main-header"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Select Main"));
        if response.clicked() {
            state.selected_tracks = vec![TrackId::MAIN];
            state.focus = None;
            state.track_focus = false;
            // A selected clip would keep its track's devices in the detail area.
            state.clear_selected_clip();
        }
        if response.double_clicked() {
            state.open_devices = Some(TrackId::MAIN);
        }
        // Main's header is `track-header[kind="main"]`.
        let main_header = crate::kit::element::TRACK_HEADER
            .attribute("kind", "main")
            .attr(crate::kit::element::Selected, selected)
            .enter();
        // Its box, as a track's header paints it: the sheet's background and gradients, or the
        // native fill.
        let fill = if selected { main_header.background() } else { panel_surface() };
        main_header.paint_with(&fixed_painter, header, crate::kit::element::Native { radius: 0.0, fill });
        if let Some(probe) = state.drop.as_mut()
            && probe.devices
            && !probe.files
            && !probe.clip
        {
            probe.offer(
                Rect::from_x_y_ranges(area.x_range(), header.y_range()).intersect(fixed),
                DropTarget::Track(TrackId::MAIN),
            );
        }
        // The top edge resizes the row: the fixed rows sit along the bottom, so they grow upward.
        let edge = Rect::from_x_y_ranges(area.x_range(), egui::Rangef::new(y - 1.0, y + 3.0)).intersect(fixed);
        let response = ui
            .interact(edge, Id::unique("arrangement-main-resize"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if response.dragged_by(egui::PointerButton::Primary) {
            state.main_height = (state.main_height - response.drag_delta().y).clamp(ROW, MAX_LANE);
        }
        // Lined up with the track names, which start after their color band; the controls in
        // the row's first line however tall it is.
        let inner = Rect::from_min_max(
            Pos2::new(header.left() + COLOR_BAND + PAD, header.top() + 2.0),
            Pos2::new(header.right() - PAD, header.top() + ROW - 2.0),
        );
        let font = theme::ui_font(theme::TEXT);
        widgets::text_in(&fixed_painter, inner, Align2::LEFT_CENTER, "Main", font, main_header.color());
        // The header holds its name only: Main's volume, meter and lanes are not inside it, as a
        // track's are not.
        drop(main_header);
        // The main volume as a track's: a bar that a drag sets (heard while dragging, one undo
        // step), a double-click back to 0 dB.
        let field = Rect::from_min_max(Pos2::new(inner.left() + inner.width() * 0.45, inner.top()), inner.max);
        // An element of its own, `#main-volume`, as the tracks' are `#arrangement-volume`: without
        // it the field paints `arrangement`'s style as its own (#1237).
        let volume_style = crate::kit::element::VALUE.id("main-volume").enter();
        let response = widgets::value_area_axis(
            ui,
            field.intersect(fixed),
            Id::unique("arrangement-main-volume"),
            "Main volume",
            widgets::format_db(state.gesture.main().copied().unwrap_or(db)),
            widgets::DragAxis::Both,
        );
        widgets::value_drag_pointer(ui.ctx(), &response, &volume_style);
        state.value_areas.push(field.intersect(fixed));
        let mut preview = state.gesture.main().copied();
        // Dragged up or across: up or right raises it, whichever the drag moves along first.
        let drag = widgets::drag_volume(ui, &response, &mut preview, db, widgets::DragAxis::Both, response.rect);
        let mine = |g: &Gesture| matches!(g, Gesture::Main(_));
        match state.gesture.value_frame(&response, drag, || Gesture::Main(db), mine) {
            Drag::Moving(v) => {
                if let Some(drag) = state.gesture.main_mut() {
                    *drag = v;
                }
                let gesture = crate::interaction::commands::gesture("main-volume");
                actions.push(Action::new("mixer.setMainVolume", json!({ "db": v, "gesture": gesture })));
            }
            Drag::Done(v) => {
                let gesture = crate::interaction::commands::gesture("main-volume");
                actions.push(Action::new("mixer.setMainVolume", json!({ "db": v, "gesture": gesture })));
            }
            Drag::Set(v) => {
                actions.push(Action::new("mixer.setMainVolume", json!({ "db": v })));
            }
            Drag::None => {}
        }
        volume_field(
            &fixed_painter,
            field,
            &volume_style,
            state.gesture.main().copied().unwrap_or(db),
            widgets::hover(ui, &response),
        );
        drop(volume_style);
        let at = lying_meter(field.left() - PAD, inner.center().y);
        let level = state.meters.main;
        meter::show(ui, &fixed_painter, at, "Main", (meter::Source::Main, "arrangement"), &level, actions);
        // Its automation: the envelope button after the name, and the lanes under the row.
        let button = Rect::from_min_size(
            Pos2::new(at.left() - PAD - ROW + 4.0, inner.top()),
            Vec2::splat((ROW - 4.0).min(inner.height())),
        );
        automation::header_button(
            ui,
            &fixed_painter,
            button.intersect(fixed),
            TrackId::MAIN,
            "Main",
            fill,
            &mut state.automation,
            &timeline.automation,
        );
        let fixed_geometry = automation::Geometry { visible: fixed, ..geometry };
        let lanes = automation::TrackLanes {
            track: TrackId::MAIN,
            name: "Main",
            color: MAIN_COLOR,
            top: header.bottom() + 1.0,
        };
        automation::show(
            ui,
            &fixed_painter,
            &fixed_geometry,
            &lanes,
            &timeline.automation,
            &mut state.automation,
            &mut state.gesture,
            actions,
        );
    }

    // Takes recording into the arrangement: a clip from where the pass began to the playhead,
    // with its notes or its waveform so far, edged in the record color (#909).
    for take in timeline.live_takes.iter().filter(|t| !t.finished) {
        let Some(row) = row_of_clips(take.track) else { continue };
        let Some(lane) = timeline.lanes.iter().find(|l| l.track == take.track) else { continue };
        paint_live_take(
            &painter.with_clip_rect(row.clip),
            row.time,
            lane,
            take,
            &x_of,
            state.beat_width,
            timeline,
            &state.clip_look(),
        );
    }

    // The crossfades between parts of two takes, over the clips (#1078).
    for cut in &timeline.comp_cuts {
        let Some(row) = row_of_clips(cut.track) else { continue };
        let Some(lane) = timeline.lanes.iter().find(|l| l.track == cut.track) else { continue };
        let inside = painter.with_clip_rect(row.clip);
        comp_crossfade(ui, &inside, row.time, cut, &lane.name, state, &x_of, actions);
    }

    // The loop region, while looping is on: a line at its start and its end down every lane, the
    // returns and Main too, so the region reads in the lanes, not only in the brace over them. It
    // follows the brace while it is dragged. `loop-line` gives its `color` and `width`.
    {
        let free = ui.input(|i| i.modifiers.alt);
        let shown = state
            .gesture
            .loop_brace()
            .copied()
            .and_then(|(grab, raw)| markers_loop::dragged_loop(timeline, state, free, grab, raw))
            .or_else(|| timeline.loop_brace.filter(|b| b.enabled).map(|b| (b.start, b.end)));
        if let Some((start, end)) = shown {
            let line = crate::kit::element::LOOP_LINE.enter();
            let style = line.style();
            let color = line.color();
            let width = style.as_ref().and_then(|s| s.width).map_or(1.5, |w| w.clamp(0.5, 6.0));
            let down = egui::Rangef::new(lanes_area.top(), fixed.bottom());
            // The timeline's width, not the view's: a beat under the track headers, on either
            // side, is hidden under them (#1197).
            let column = Rect::from_x_y_ranges(time.x_range(), down);
            let line_painter = painter.with_clip_rect(column);
            for beat in [start, end] {
                let x = x_of(beat).round() + 0.5;
                if column.x_range().contains(x) && color.a() > 0 {
                    line_painter.vline(x, down, egui::Stroke::new(width, color));
                }
            }
        }
    }

    // A clip dragged onto another lane is drawn there, over everything in that lane.
    if let Some((lane, clip, start)) = ghost
        && let Some(drag) = state.gesture.clip().copied().or(state.landing)
        && let Some(row) = row_of_clips(drag.target)
        && let Some(target) = timeline.lanes.iter().find(|l| l.track == drag.target)
    {
        let rect = clip_rect(row.time, start, clip.length, &x_of);
        let lane_look = Lane { color: lane.color, mute: target.mute, ..target.clone() };
        paint_clip(
            &painter.with_clip_rect(row.clip),
            rect,
            clip::clip_ends(start, clip.length, &x_of),
            &lane_look,
            clip,
            Shown::of(clip),
            start,
            &x_of,
            state.beat_width,
            timeline,
            true,
            &state.clip_look(),
        );
        // Its gain envelope goes with it, drawn as on any clip not being edited.
        if let Some(view) = &clip.audio_view {
            let place = crate::arrangement::envelope::Place {
                rect: wave_area(rect),
                origin: x_of(start),
                beat_width: state.beat_width,
                ink: ink_on(motion::mix(panel_surface(), rgb(clip.color), 0.82)),
                site: "arrangement",
            };
            let snap = |elapsed: f64| elapsed;
            crate::arrangement::envelope::show(
                ui,
                &painter.with_clip_rect(row.clip),
                place,
                clip.id,
                &clip.name,
                view,
                false,
                &snap,
                actions,
            );
        }
    }

    // The empty space under the last lane: buttons that add a track, and new tracks for what
    // the browser drops there, at the beat under the pointer.
    let empty =
        Rect::from_min_max(Pos2::new(area.left(), tracks_bottom + 1.0), Pos2::new(area.right(), lanes_area.bottom()));
    let empty_time = Rect::from_x_y_ranges(time.x_range(), empty.y_range());
    if empty_time.is_positive() {
        let space = ui.interact(empty_time, Id::unique("arrangement-empty-space"), Sense::click());
        // A click there lets go of what is selected: the clips, the time selection (the loop's
        // too, which a click on the brace selects over every track) and the take pieces.
        if space.clicked() {
            state.clear_selected_clip();
            state.time_selection = None;
            state.clear_take_selection();
            state.take_lanes_picked.clear();
        }
        let menu = crate::interaction::empty_space::EmptyMenu {
            selection: &state.selected_tracks,
            tracks_copied: state.tracks_copied,
        };
        crate::interaction::empty_space::empty_space_menu(&space, &menu, actions);
    }
    if empty.height() > theme::ROW + 4.0 {
        let buttons = Rect::from_x_y_ranges(time.x_range(), empty.y_range());
        crate::interaction::empty_space::empty_space(ui, &painter, buttons, actions);
    }
    let beat_at =
        |x: f32, free: bool| grid.place(f64::from((x - time.left() + state.scroll.x) / state.beat_width), free, false);
    let free = ui.input(|i| i.modifiers.alt);
    let lanes = Rect::from_x_y_ranges(time.x_range(), egui::Rangef::new(marker_row.bottom(), area.bottom()));
    state.pointer_beat =
        ui.ctx().pointer_hover_pos().filter(|p| lanes.contains(*p)).map(|p| beat_at(p.x, false).max(0.0));
    // A new track's row as tall as a new track's lane is drawn, for the files carried over.
    let new_lane_height = state.zoomed_height().round().max(MIN_LANE);
    if let Some(probe) = state.drop.as_mut() {
        for row in rows.iter() {
            let Some(lane) = timeline.lanes.iter().find(|l| l.track == row.track) else { continue };
            if lane.kind != ColumnKind::Track {
                // Devices alone land on a group or a return too, on its header or its lane, as
                // on its column in the Launcher view.
                if probe.devices && !probe.files && !probe.clip {
                    let whole = Rect::from_x_y_ranges(area.x_range(), row.clip.y_range());
                    probe.offer(whole, DropTarget::Track(row.track));
                }
                continue;
            }
            if !probe.clip {
                probe.offer(Rect::from_x_y_ranges(headers, row.clip.y_range()), DropTarget::Track(row.track));
            }
            if probe.files {
                let beat = beat_at(probe.pointer.x, free);
                let x = x_of(beat);
                let mark =
                    Rect::from_x_y_ranges(egui::Rangef::new(x, (x + 2.0).min(row.clip.right())), row.clip.y_range());
                if probe.offer(row.clip, DropTarget::Lane { track: row.track, beat }) && probe.area.is_some() {
                    let ink = crate::kit::element::DROP_TARGET.attribute("kind", "insert").look().color();
                    painter.rect_filled(mark, 0.0, ink);
                }
            } else {
                probe.offer(row.clip, DropTarget::Track(row.track));
            }
        }
        if !probe.clip && empty.height() > 0.0 && empty.contains(probe.pointer) {
            let beat = beat_at(probe.pointer.x.max(time.left()), free);
            probe.offer(empty, DropTarget::NewTracks { beat: Some(beat), scene: None });
        }
        if let Some(target_area) = probe.area {
            let target = crate::kit::element::DROP_TARGET.attribute("kind", "area").look();
            let outline = target.color();
            painter.rect_stroke(
                target_area.shrink(0.5),
                0.0,
                egui::Stroke::new(1.5, outline),
                egui::StrokeKind::Inside,
            );
            // The files as the clips they become: each at its length, where it lands, on the
            // track dropped on and on the new tracks below the tracks, laid out as `clip.addFiles`
            // lays them out (› `drop::ghost_layout`).
            let start = match probe.target {
                Some(DropTarget::Lane { beat, .. } | DropTarget::NewTracks { beat: Some(beat), .. }) => Some(beat),
                _ => None,
            };
            if let Some(start) = start
                && !probe.clip
                && !probe.dropped.is_empty()
            {
                let target_track = match probe.target {
                    Some(DropTarget::Lane { track, .. }) => Some(track),
                    _ => None,
                };
                let target_row = target_track.and_then(|t| rows.iter().find(|r| r.track == t));
                // An empty track takes the first file's kind, as the drop turns it.
                let target_audio = target_track.and_then(|t| timeline.lanes.iter().find(|l| l.track == t)).map(|l| {
                    let empty = probe.empty_tracks.contains(&l.track);
                    crate::interaction::drop::target_kind(!l.notes, empty, &probe.dropped)
                });
                let ghosts = crate::interaction::drop::ghost_layout(
                    &probe.dropped,
                    target_audio,
                    probe.separate,
                    start,
                    bar_beats,
                );
                let new_rows = ghosts.iter().map(|g| g.row).max().unwrap_or(0);
                let height = ghost_row_height(new_lane_height, empty.height(), new_rows);
                let fill = target.background_or(target.color().gamma_multiply(0.28));
                let ghost_painter = painter.with_clip_rect(Rect::from_x_y_ranges(
                    time.x_range(),
                    egui::Rangef::new(lanes_area.top(), lanes_area.bottom()),
                ));
                for ghost in &ghosts {
                    let rows_y = match (ghost.row, target_row) {
                        (0, Some(row)) => row.time.y_range(),
                        (0, None) => continue,
                        (n, _) => {
                            let top = empty.top() + (n - 1) as f32 * height + 1.0;
                            egui::Rangef::new(top, top + height - 2.0)
                        }
                    };
                    let x = egui::Rangef::new(
                        x_of(ghost.start),
                        x_of(ghost.start + ghost.length).max(x_of(ghost.start) + 2.0),
                    );
                    let rect = Rect::from_x_y_ranges(x, rows_y);
                    ghost_painter.rect_filled(rect, 2.0, fill);
                    ghost_painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.0, outline), egui::StrokeKind::Inside);
                    if rect.height() >= 12.0 && rect.width() >= 24.0 {
                        widgets::text_in(
                            &ghost_painter.with_clip_rect(rect.intersect(ghost_painter.clip_rect())),
                            rect.shrink2(Vec2::new(5.0, 0.0)),
                            Align2::LEFT_TOP,
                            &ghost.name,
                            theme::ui_font(theme::TEXT_SMALL),
                            target.color_or(crate::kit::element::caption_ink()),
                        );
                    }
                }
            }
        }
    }

    // The header column's inner edge resizes it: `divider#arrangement-header-splitter`, which shows
    // only where a theme gives it a `background-color` (#1023).
    let edge = Rect::from_x_y_ranges(egui::Rangef::new(edge_x - 3.0, edge_x + 3.0), area.y_range());
    let divider = crate::kit::divider::show(
        ui,
        crate::kit::divider::Divider {
            name: "arrangement-header-splitter",
            key: Id::unique("arrangement-header-edge"),
            strip: edge,
            across: true,
            label: "Track header width",
            size: state.header_width,
            grows_forward: state.headers_left,
            bounds: (header_least(max_header), HEADER_COLUMN_RANGE.1.min(max_header)),
            closed: false,
        },
    );
    if let Some(width) = divider.size {
        state.header_width = width;
    }
    if let Some(fill) = divider.style.style().filter(|s| s.authored.background).map(|s| s.background) {
        painter.rect_filled(edge, 0.0, fill);
    }
    drop(divider);

    if let Some(strip) = elapsed_strip {
        elapsed::draw(ui, strip, headers, time, &axis, timeline);
    }

    // Playhead through ruler and lanes.
    if (timeline.running || timeline.beat > 0.0)
        && let Some(stroke) = playhead_stroke
    {
        let x = x_of(timeline.beat).round() + 0.5;
        if x >= time.left() && x <= time.right() {
            painter.vline(x, time.y_range(), stroke);
        }
    }
    if ruler_zoom && let Some(pos) = ui.ctx().pointer_latest_pos() {
        crate::detail::piano_roll::draw_magnifier(ui, pos);
    }
    // With the toolbar on, the view says when it has the focus (the tool keys act on it): a ring
    // over its contents, all round.
    if state.toolbar && state.has_focus {
        let ring = crate::kit::element::ARRANGEMENT.look().accent();
        ui.painter().rect_stroke(inside, 0.0, Stroke::new(1.0, ring), StrokeKind::Inside);
    }
}

/// A time selection just painted moves the play start marker to its start, so Play starts there
/// (#937); while playing, playback goes on where it is and the next start begins there.
fn play_from_selection(state: &ArrangementViewState, timeline: &Timeline, actions: &mut Vec<Action>) {
    // The ruler reaches past the last beat a start may be on.
    if let Some(start) = state.time_selection.as_ref().map(|s| s.start.min(suhina_engine::MAX_START_BEAT))
        && (start - timeline.start_beat).abs() > 1e-9
    {
        actions.push(Action::new("transport.setStart", json!({ "beats": start })));
    }
}

/// The lowest a carried file's row below the tracks is drawn: its name still fits.
const MIN_GHOST_ROW: f32 = 18.0;

/// How tall each of `rows` new tracks' rows is drawn while files hover over the empty space
/// below the tracks, `room` tall: as tall as a new track's lane (`lane`), lower when they would not
/// all fit, so every file shows at once also zoomed in, down to [`MIN_GHOST_ROW`].
fn ghost_row_height(lane: f32, room: f32, rows: usize) -> f32 {
    if rows == 0 || !room.is_finite() || room <= 0.0 {
        return lane;
    }
    let fitted = (room / rows as f32).floor();
    fitted.min(lane).max(MIN_GHOST_ROW.min(lane))
}

#[cfg(test)]
#[path = "arrangement_view_tests.rs"]
mod tests;
