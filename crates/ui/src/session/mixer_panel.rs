// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Arrangement view's mixer: a panel of the Launcher's channel strips, a name below each, for
//! every track, group, bus and return, with Main fixed at the right edge
//! (`docs/spec/arrangement-mixer.md`). The strips, the headers and what a click on either does are
//! the Launcher view's own ([`crate::session::session_view`], [`crate::session::mixer_strip`]);
//! this places them, scrolls them sideways and draws those in view.

use egui::{Id, Pos2, Rect, Sense, StrokeKind, Ui};
use suhina_engine::model::TrackId;

use crate::interaction::drop::DropTarget;
use crate::interaction::empty_space::{EmptyMenu, empty_space_menu};
use crate::interaction::grid::{Column, ColumnKind, TrackGrid};
use crate::interaction::nesting;
use crate::kit::element::DROP_TARGET;
use crate::kit::theme;
use crate::kit::widgets::{self, Action};
use crate::session::session_view::{self, BUS_GAP, SessionViewState, TrackContext};
use crate::settings::view_settings::MIXER_HEIGHTS;

/// The gap between the other strips and Main.
const MAIN_GAP: f32 = 8.0;

/// What the panel keeps between frames that is its own rather than the Launcher mixer's.
#[derive(Debug, Default)]
pub struct PanelState {
    /// The strips' height in points, without their headers (Settings keeps it; 0 is the default).
    pub height: f32,
    /// The height a drag of the panel's splitter has reached.
    pub(crate) dragged: Option<f32>,
    /// The strips' height from before the I/O button grew the panel, to go back to when the I/O
    /// sections are hidden again.
    pub io_restore: Option<f32>,
    /// How far the strips are scrolled to the left.
    pub scroll: f32,
    /// The middle button is held after being pressed over the strips: they follow it.
    panning: bool,
    /// The selection the panel has already scrolled to.
    pub(crate) followed: Vec<TrackId>,
}

impl PanelState {
    /// The strips' height the user wants: the one being dragged to, else the saved one.
    pub(crate) fn strips(&self) -> f32 {
        let saved = if self.height > 0.0 { self.height } else { MIXER_HEIGHTS.1 as f32 };
        self.dragged.unwrap_or(saved).clamp(MIXER_HEIGHTS.0 as f32, MIXER_HEIGHTS.2 as f32)
    }
}

/// The height of the headers below the strips, the line above them included.
pub(crate) fn header_room() -> f32 {
    session_view::header_height() + 1.0
}

/// Where a strip stands in the scrolled row.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    /// Its index among the grid's columns.
    column: usize,
    /// Its left edge from the start of the row, and its width.
    left: f32,
    width: f32,
}

/// Every strip but Main's, left to right: tracks with their groups, a gap, the buses, the returns.
/// `hidden` are the tracks folded away in a group. The returns are
/// `returns` points wide ([`session_view::column_width`]). Returns the row's whole width too.
fn places(grid: &TrackGrid, hidden: &std::collections::BTreeSet<TrackId>, returns: f32) -> (Vec<Place>, f32) {
    let mut left = 0.0;
    let mut before: Option<ColumnKind> = None;
    let mut places = Vec::new();
    let order = |column: &Column| match column.kind {
        ColumnKind::Bus => 1,
        ColumnKind::Return => 2,
        _ => 0,
    };
    let mut columns: Vec<(usize, &Column)> =
        grid.columns.iter().enumerate().filter(|(_, c)| !hidden.contains(&c.track)).collect();
    columns.sort_by_key(|(_, c)| order(c));
    for (column, c) in columns {
        // One gap, where the tracks end.
        if order(c) > 0 && before.is_some_and(|kind| !matches!(kind, ColumnKind::Bus | ColumnKind::Return)) {
            left += BUS_GAP;
        }
        let width = session_view::column_width(c, returns);
        places.push(Place { column, left, width });
        left += width + 1.0;
        before = Some(c.kind);
    }
    (places, left)
}

/// The scroll that shows the strip at `place` whole in a row `room` wide scrolled by `scroll`:
/// the same one while it is in view already.
fn revealed(scroll: f32, room: f32, place: Place) -> f32 {
    if place.left < scroll || place.width > room {
        place.left
    } else if place.left + place.width > scroll + room {
        place.left + place.width - room
    } else {
        scroll
    }
}

/// Draws the panel in the space left in `ui`. Its selection is `state`'s, which the window
/// copies in from the Arrangement view before and back after.
pub fn show(ui: &mut Ui, grid: &TrackGrid, state: &mut SessionViewState, actions: &mut Vec<Action>) {
    // The strips and headers are the Launcher's, so a sheet's rules for them there hold here too.
    let style = crate::kit::element::SESSION.attribute("kind", "mixer").enter();
    let mut styled = style.ui(ui);
    let ui = &mut *styled;
    let whole = ui.available_rect_before_wrap();
    ui.allocate_rect(whole, Sense::hover());
    let painter = ui.painter_at(whole);
    let area = style.paint(&painter, whole).content;
    let line = |kind| crate::kit::element::SEPARATOR.attribute("kind", kind).look().color();
    let (band_line, column_line) = (line("band"), line("column"));

    state.named_above = true;
    state.reserve_input = grid.columns.iter().any(|c| c.plays_audio);

    let header = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - session_view::header_height()), area.max);
    let strips = Rect::from_min_max(area.min, Pos2::new(area.right(), header.top() - 1.0));
    if strips.height() <= 0.0 {
        return;
    }
    let main_width = crate::kit::skin::current().session.scene_width.map_or(theme::SCENE_COLUMN, f32::from);
    let main_x = (area.right() - main_width).max(area.left());
    let row = Rect::from_min_max(area.min, Pos2::new((main_x - 1.0 - MAIN_GAP).max(area.left()), area.bottom()));

    let tracks = TrackContext::new(grid, session_view::track_places(grid), state.tracks_copied);
    let hidden = nesting::hidden(&tracks.places, &state.folded);
    let (places, width) = places(grid, &hidden, state.return_width);
    scroll(ui, row, (&places, width), grid, state);
    painter.hline(area.x_range(), header.top() - 0.5, theme::hairline(band_line));

    let mut spans: Vec<(&Column, egui::Rangef)> = Vec::new();
    let clipped = painter.with_clip_rect(row);
    for place in &places {
        let Some(column) = grid.columns.get(place.column) else { continue };
        let left = row.left() + place.left - state.panel.scroll;
        let span = egui::Rangef::new(left, left + place.width);
        // Only the strips in view are laid out and drawn.
        if span.max < row.left() || span.min > row.right() {
            continue;
        }
        spans.push((column, span));
        let head = Rect::from_x_y_ranges(span, header.y_range()).intersect(row);
        session_view::column_header(ui, &clipped, head, column, &tracks, state, actions);
        // A track's number is its place in the track list, folded tracks counted, returns not.
        let before = grid.columns.iter().take(place.column + 1);
        let number = before.filter(|c| c.kind != ColumnKind::Return).count();
        let strip = Rect::from_x_y_ranges(span, strips.y_range());
        let strip_painter = clipped.with_clip_rect(strips.intersect(row));
        let id = Id::unique(("mixer-panel", column.track.0));
        session_view::track_strip(ui, &strip_painter, strip, column, &tracks, number, state, id, actions);
        clipped.vline(span.max + 0.5, area.y_range(), theme::hairline(column_line));
        session_view::selected_outline(&clipped, Rect::from_x_y_ranges(span, area.y_range()), column, state);
    }

    // The empty space after the last strip: the menu the space after the tracks has.
    let empty =
        Rect::from_min_max(Pos2::new((row.left() + width - state.panel.scroll).max(row.left()), area.top()), row.max);
    if empty.width() > 1.0 {
        let space = ui.interact(empty, Id::unique("mixer-panel-empty-space"), Sense::click());
        let selection = state.header_tracks();
        empty_space_menu(&space, &EmptyMenu { selection: &selection, tracks_copied: state.tracks_copied }, actions);
    }

    // Devices dropped on a strip or its header go onto its track.
    if let Some(probe) = state.drop.as_mut()
        && probe.devices
        && !probe.files
        && !probe.clip
    {
        for (column, span) in &spans {
            probe.offer(Rect::from_x_y_ranges(*span, area.y_range()).intersect(row), DropTarget::Track(column.track));
        }
    }
    move_track(ui, &clipped, area, &spans, &tracks, state, actions);

    // Main, fixed at the right edge.
    painter.vline(main_x - 0.5, area.y_range(), theme::hairline(band_line));
    let main = egui::Rangef::new(main_x, area.right());
    let main_header = Rect::from_x_y_ranges(main, header.y_range());
    let main_strip = Rect::from_x_y_ranges(main, strips.y_range());
    session_view::main_areas(ui, main_header, main_strip, "mixer-panel-main", state);
    let content = session_view::main_header(&painter, main_header, state.selected == Some(TrackId::MAIN));
    if session_view::io_button(ui, &painter.with_clip_rect(main_header), content, state.show_io) {
        session_view::toggle_panel_io(state, strips.height());
    }
    let main_painter = painter.with_clip_rect(main_strip);
    session_view::main_strip(ui, &main_painter, main_strip, grid, &style, state, actions);
    if let Some(target) = state.drop.as_ref().and_then(|probe| probe.area) {
        let color = DROP_TARGET.attribute("kind", "area").look().color();
        painter.rect_stroke(target.shrink(0.5), 0.0, egui::Stroke::new(1.5, color), StrokeKind::Inside);
    }
}

/// Scrolls the strips sideways: Shift and the wheel, a sideways swipe, the middle button held,
/// and a track newly selected that is out of sight.
fn scroll(ui: &Ui, row: Rect, (places, width): (&[Place], f32), grid: &TrackGrid, state: &mut SessionViewState) {
    let fields = std::mem::take(&mut state.value_areas);
    let lists = std::mem::take(&mut state.scroll_areas);
    if let Some(pointer) = widgets::pointer_over(ui, row) {
        // Ctrl and the wheel over a value are the value's; a list under the pointer scrolls itself
        // up and down, and a sideways swipe over it still moves the strips.
        let on_field = widgets::wheel_moves_value(ui) && fields.iter().any(|rect| rect.contains(pointer));
        let on_list = lists.iter().any(|rect| rect.contains(pointer));
        if !on_field {
            let delta = ui.input(|i| i.smooth_scroll_delta());
            state.panel.scroll -= if on_list && delta.x.abs() <= delta.y.abs() { 0.0 } else { delta.x };
        }
    }
    let (pressed, down, delta) = ui.input(|i| {
        (
            i.pointer.button_pressed(egui::PointerButton::Middle),
            i.pointer.button_down(egui::PointerButton::Middle),
            i.pointer.delta(),
        )
    });
    if pressed {
        state.panel.panning = widgets::pointer_over(ui, row).is_some();
    }
    if !down {
        state.panel.panning = false;
    }
    if state.panel.panning {
        state.panel.scroll -= delta.x;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    // Not while a button is held: a drag in the timeline must not move the strips.
    if state.panel.followed != state.selected_tracks && !ui.input(|i| i.pointer.any_down()) {
        let new = state.selected_tracks.iter().find(|track| !state.panel.followed.contains(track)).copied();
        let place = new.and_then(|track| {
            places.iter().find(|p| grid.columns.get(p.column).is_some_and(|c| c.track == track)).copied()
        });
        if let Some(place) = place {
            state.panel.scroll = revealed(state.panel.scroll, row.width(), place);
        }
        state.panel.followed.clone_from(&state.selected_tracks);
    }
    state.panel.scroll = state.panel.scroll.clamp(0.0, (width - row.width()).max(0.0));
}

/// Marks where a header dragged over the strips would put its track, and moves it there when it
/// is let go (`track.moveTo`), within the places the track order allows.
fn move_track(
    ui: &Ui,
    painter: &egui::Painter,
    area: Rect,
    spans: &[(&Column, egui::Rangef)],
    tracks: &TrackContext<'_>,
    state: &mut SessionViewState,
    actions: &mut Vec<Action>,
) {
    let target_of = |x: f32| {
        spans.iter().find(|(_, span)| span.contains(x)).map(|(column, span)| {
            let fraction = (x - span.min) / span.span().max(1.0);
            (*column, *span, nesting::Placement::at(fraction, column.kind == ColumnKind::Group))
        })
    };
    if let Some(dragged) = &state.track_drag
        && let Some(pointer) = ui.ctx().pointer_interact_pos()
        && let Some((column, span, placement)) = target_of(pointer.x)
        && nesting::drop_action(&tracks.places, &dragged.tracks, column.track, placement).is_some()
    {
        if placement == nesting::Placement::Inside {
            let color = DROP_TARGET.attribute("kind", "area").look().color();
            let target = Rect::from_x_y_ranges(span, area.y_range());
            painter.rect_stroke(target.shrink(1.0), 0.0, egui::Stroke::new(2.0, color), StrokeKind::Inside);
        } else {
            let x = if placement == nesting::Placement::After { span.max + 0.5 } else { span.min - 0.5 };
            let color = DROP_TARGET.attribute("kind", "insert").look().color();
            painter.vline(x, area.y_range(), egui::Stroke::new(2.0, color));
        }
    }
    if let Some((dragged, x)) = state.track_drop.take()
        && let Some((column, _, placement)) = target_of(x)
        && let Some(action) = nesting::drop_action(&tracks.places, &dragged.tracks, column.track, placement)
    {
        actions.push(action);
    }
}

#[cfg(test)]
#[path = "mixer_panel_tests.rs"]
mod tests;
