// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The marker row and the loop brace above the lanes.

use super::*;
use crate::kit::menu::icons;

/// The markers in the row under the ruler: each a line at its beat with its name beside it. A
/// click jumps there, a drag moves it (on the clip grid; Alt: free), a right-click renames or
/// deletes it (`docs/spec/arrangement-editing.md` › Markers).
pub(super) fn marker_flags(
    ui: &Ui,
    timeline: &Timeline,
    state: &mut ArrangementViewState,
    actions: &mut Vec<Action>,
    row: Rect,
    x_of: &dyn Fn(f64) -> f32,
) {
    let painter = ui.painter_at(row);
    let font = theme::ui_font(theme::TEXT_SMALL);
    let shown_beat = |state: &ArrangementViewState, id: u64, beat: f64| match state.gesture.marker().copied() {
        Some((i, raw)) if i == id => {
            let free = ui.input(|input| input.modifiers.alt);
            let bar_beats = if timeline.bar_beats > 0.0 { timeline.bar_beats } else { 4.0 };
            ruler_beat(raw, arrangement_grid(state.grid, state.beat_width, bar_beats), free)
        }
        _ => beat,
    };
    // A deleted or scrolled-away marker no longer paints its popup. Retire that popup and
    // its draft even though there is no response left to tell us it closed.
    let previous = state.marker_popup.take();
    for (n, marker) in timeline.markers.iter().enumerate() {
        let beat = shown_beat(state, marker.id, marker.beat);
        let x = x_of(beat).round() + 0.5;
        // The tag ends where the next marker starts, so names never cover each other.
        let next = timeline.markers.get(n + 1).map_or(f32::INFINITY, |m| x_of(shown_beat(state, m.id, m.beat)));
        let width = (widgets::text_width(ui, &marker.name, font.clone()) + 2.0 * 3.0 + 2.0)
            .clamp(MARKER.x, MARKER_TAG_MAX)
            .min((next - x - 1.0).max(MARKER.x));
        let tag = Rect::from_min_max(Pos2::new(x, row.top() + 1.0), Pos2::new(x + width, row.bottom() - 1.0));
        if tag.right() < row.left() || tag.left() > row.right() {
            continue;
        }
        let id = Id::unique(("arrangement-marker", marker.id));
        let response = ui.interact(tag.expand2(Vec2::new(2.0, 0.0)), id, Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Marker {}", marker.name)));
        let dragged = state.gesture.marker().is_some_and(|&(i, _)| i == marker.id);
        // `marker`, `[checked]` while it is dragged: its tag's background, its line's border
        // color and its name's color.
        let el = crate::kit::element::MARKER.response(&response).attr(crate::kit::element::Checked, dragged).enter();
        painter.rect_filled(tag, 0.0, el.background());
        painter.vline(x, row.y_range(), theme::hairline(el.border()));
        widgets::text_in(
            &painter,
            tag.shrink2(Vec2::new(3.0, 0.0)).translate(Vec2::new(1.0, 0.0)),
            Align2::LEFT_CENTER,
            &marker.name,
            font.clone(),
            el.color(),
        );
        drop(el);

        if response.clicked() {
            // A click loops from the marker to the next one and jumps there, so a section is
            // looped with one click; the last marker only jumps.
            if let Some(next) = timeline.markers[n + 1..].iter().find(|m| m.beat > marker.beat) {
                actions.push(Action::new(
                    "transport.setLoop",
                    json!({ "start": marker.beat, "end": next.beat, "enabled": true }),
                ));
            }
            actions.push(Action::new("marker.jump", json!({ "index": { "id": marker.id } })));
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            state.gesture.begin(Gesture::Marker((marker.id, marker.beat)));
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(pointer) = response.interact_pointer_pos()
            && let Some((i, raw)) = state.gesture.marker_mut()
            && *i == marker.id
        {
            // Where the pointer is, in beats, unsnapped: snapping happens as it is shown.
            *raw = f64::from((pointer.x - row.left() + state.scroll.x) / state.beat_width);
        }
        if response.drag_stopped() && state.gesture.marker().is_some_and(|&(i, _)| i == marker.id) {
            let to = shown_beat(state, marker.id, marker.beat);
            state.gesture.end_marker(|_| true);
            if to != marker.beat {
                actions.push(Action::new("marker.move", json!({ "index": { "id": marker.id }, "beat": to })));
            }
        }
        let draft_id = Id::unique(("marker-rename", marker.id));
        let menu = egui::Popup::context_menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let popup_id = menu.get_id();
        crate::kit::menu::show(menu, |ui| {
            state.marker_popup = Some((popup_id, draft_id));
            let mut draft: String = ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| marker.name.clone());
            let field = crate::kit::widgets::text_input(
                ui,
                egui::TextEdit::singleline(&mut draft).id(draft_id).hint_text("Marker name").desired_width(140.0),
            );
            field.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Rename marker {}", marker.name))
            });
            ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let rename = crate::kit::menu::command(ui, icons::RENAME, "Rename", None, true).clicked();
            let name = draft.trim().to_string();
            if entered || rename {
                if !name.is_empty() && name != marker.name {
                    actions.push(Action::new("marker.rename", json!({ "index": { "id": marker.id }, "name": name })));
                    ui.close();
                } else if rename {
                    // Rename names the field as the thing to edit: the click puts the caret in it
                    // with the whole old name picked, so typing replaces it.
                    field.request_focus();
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), draft_id) {
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(draft.chars().count()),
                        );
                        state.cursor.set_char_range(Some(all));
                        state.store(ui.ctx(), draft_id);
                    }
                } else {
                    ui.close();
                }
            }
            if crate::kit::menu::command(ui, icons::RIGHT, "Jump to marker", None, true).clicked() {
                actions.push(Action::new("marker.jump", json!({ "index": { "id": marker.id } })));
                ui.close();
            }
            if crate::kit::menu::command(ui, icons::DELETE, "Delete marker", None, true).clicked() {
                actions.push(Action::new("marker.delete", json!({ "index": { "id": marker.id } })));
                ui.close();
            }
            super::lane_menu::grid_section(ui, state);
        });
    }
    if let Some((popup, draft)) = previous.filter(|old| Some(*old) != state.marker_popup) {
        egui::Popup::close_id(ui.ctx(), popup);
        ui.ctx().data_mut(|d| d.remove::<String>(draft));
    }
}

/// The loop region as the row under the ruler draws it while a drag in it changes it, on the
/// ruler's grid (Alt: free). `None` while a new region is no wider than a grid step.
pub(super) fn dragged_loop(
    timeline: &Timeline,
    state: &ArrangementViewState,
    free: bool,
    grab: LoopGrab,
    raw: f64,
) -> Option<(f64, f64)> {
    let bar_beats = if timeline.bar_beats > 0.0 { timeline.bar_beats } else { 4.0 };
    let snap = |beat: f64| ruler_beat(beat, arrangement_grid(state.grid, state.beat_width, bar_beats), free);
    let brace = timeline.loop_brace.map(|b| (b.start, b.end));
    let (start, end) = match (grab, brace) {
        (LoopGrab::New(anchor), _) => {
            let to = snap(raw);
            (anchor.min(to), anchor.max(to))
        }
        (LoopGrab::Start, Some((_, end))) => (snap(raw).min(end), end),
        (LoopGrab::End, Some((start, _))) => (start, snap(raw).max(start)),
        (LoopGrab::Body(into), Some((start, end))) => {
            let to = snap((raw - into).max(0.0));
            (to, to + (end - start))
        }
        _ => return None,
    };
    (end > start && start >= 0.0 && end <= suhina_engine::MAX_START_BEAT).then_some((start, end))
}

/// The loop brace in its row under the ruler: a bar from the loop start to the loop end, bright
/// while looping is on. Dragging on the row draws a new region and turns looping on; dragging an
/// end of the brace moves that end, dragging its middle moves it (on the ruler's grid; Alt:
/// free); a click on it selects its span in time over every track, ready to be dragged, and a
/// double click turns looping off without losing the range (Ctrl+L toggles it;
/// `docs/spec/arrangement-editing.md` › Loop region).
pub(super) fn loop_brace(
    ui: &Ui,
    timeline: &Timeline,
    state: &mut ArrangementViewState,
    actions: &mut Vec<Action>,
    row: Rect,
    x_of: &dyn Fn(f64) -> f32,
    previous: Option<PreviousClick>,
) {
    let painter = ui.painter_at(row);
    let free = ui.input(|i| i.modifiers.alt);
    let raw_at = |x: f32, state: &ArrangementViewState| f64::from((x - row.left() + state.scroll.x) / state.beat_width);
    let response = ui.interact(row, Id::unique("arrangement-loop-row"), Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Loop brace"));

    // Which part of the brace is under `x`.
    let brace_x = timeline.loop_brace.map(|b| (x_of(b.start), x_of(b.end)));
    let part = |x: f32| -> Option<LoopGrab> {
        let (left, right) = brace_x?;
        Some(match loop_bar_part(x, left, right)? {
            LoopBarPart::Start => LoopGrab::Start,
            LoopBarPart::End => LoopGrab::End,
            LoopBarPart::Body => LoopGrab::Body(0.0),
        })
    };
    if let Some(pointer) = response.hover_pos() {
        match part(pointer.x) {
            // A two-way arrow over an end, which a drag stretches; the four-way move arrow over the
            // middle, which a drag moves.
            Some(LoopGrab::Start | LoopGrab::End) => ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal),
            Some(_) => ui.ctx().set_cursor_icon(egui::CursorIcon::Move),
            None => {}
        }
    }

    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos())
    {
        let raw = raw_at(origin.x, state);
        let bar_beats = if timeline.bar_beats > 0.0 { timeline.bar_beats } else { 4.0 };
        let grab = match (part(origin.x), timeline.loop_brace) {
            (Some(LoopGrab::Body(_)), Some(brace)) => LoopGrab::Body(raw - brace.start),
            (Some(grab), _) => grab,
            (None, _) => {
                LoopGrab::New(ruler_beat(raw, arrangement_grid(state.grid, state.beat_width, bar_beats), free))
            }
        };
        state.gesture.begin(Gesture::Loop((grab, raw)));
    }
    if response.dragged_by(egui::PointerButton::Primary)
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let at = raw_at(pointer.x, state);
        if let Some((_, raw)) = state.gesture.loop_brace_mut() {
            *raw = at;
        }
    }
    let dragged =
        state.gesture.loop_brace().copied().and_then(|(grab, raw)| dragged_loop(timeline, state, free, grab, raw));
    // While the brace (or an end of it) is dragged, the time selection follows it on the tracks
    // the selection is on (the selected tracks, with none), so the stretch looped reads in their
    // lanes as it moves.
    if let (Some((start, end)), Some((grab, _))) = (dragged, state.gesture.loop_brace().copied())
        && !matches!(grab, LoopGrab::New(_))
    {
        let tracks = state
            .time_selection()
            .map(|s| s.tracks.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| state.selected_tracks.clone());
        let moved = state.time_selection().is_none_or(|s| s.start != start || s.end != end);
        if !tracks.is_empty() && moved {
            state.set_time_selection(Some(TimeSelection { tracks, start, end, row: None }));
        }
    }
    if response.drag_stopped()
        && let Some((grab, _)) = state.gesture.end_loop_brace(|_| true)
        && let Some((start, end)) = dragged
    {
        let unchanged = timeline.loop_brace.is_some_and(|b| b.start == start && b.end == end);
        // The brace moved shows its new span as the time selection on the tracks the selection
        // was on (the selected tracks, with none), so the stretch looped reads in their lanes.
        if !matches!(grab, LoopGrab::New(_)) && !unchanged {
            let tracks = state
                .time_selection()
                .map(|s| s.tracks.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| state.selected_tracks.clone());
            if !tracks.is_empty() {
                state.set_time_selection(Some(TimeSelection { tracks, start, end, row: None }));
            }
        }
        match grab {
            // A new region is meant to be heard: it turns looping on.
            LoopGrab::New(_) => {
                actions.push(Action::new("transport.setLoop", json!({ "start": start, "end": end, "enabled": true })));
            }
            _ if !unchanged => {
                actions.push(Action::new("transport.setLoop", json!({ "start": start, "end": end })));
                // The play start marker goes to the loop's start, as a time selection made on the
                // ruler takes it to its start: the next play, and Ctrl+V, begin there.
                if (start - timeline.start_beat).abs() > 1e-9 {
                    actions.push(Action::new("transport.setStart", json!({ "beats": start })));
                }
            }
            _ => {}
        }
    }
    // A click on the brace selects its span in time over every track; one beside it does
    // nothing.
    if response.clicked()
        && let Some(pointer) = response.interact_pointer_pos()
        && part(pointer.x).is_some()
        && let Some(brace) = timeline.loop_brace
    {
        let hits_brace = |pos: Pos2| row.contains(pos) && part(pos.x).is_some();
        let double = match previous {
            Some(PreviousClick::Earlier(RowClick::Brace)) => true,
            Some(PreviousClick::ThisFrame { first, second }) => hits_brace(first) && hits_brace(second),
            _ => false,
        };
        if !double {
            state.row_click = Some((RowClick::Brace, pointer, ui.input(|i| i.time)));
        } else if brace.enabled {
            actions.push(Action::new("transport.setLoopEnabled", json!({ "enabled": false })));
        }
        let tracks = timeline.lanes.iter().map(|l| l.track).collect();
        state.set_time_selection(Some(TimeSelection { tracks, start: brace.start, end: brace.end, row: None }));
        // And the play start marker to the loop's start, as for a moved brace.
        if (brace.start - timeline.start_beat).abs() > 1e-9 {
            actions.push(Action::new("transport.setStart", json!({ "beats": brace.start })));
        }
    }
    crate::kit::menu::context(&response, |ui| {
        let on = timeline.loop_brace.is_some_and(|b| b.enabled);
        if crate::kit::menu::command(ui, icons::LOOP, if on { "Turn loop off" } else { "Turn loop on" }, None, true)
            .clicked()
        {
            actions.push(Action::new("transport.setLoopEnabled", json!({ "enabled": !on })));
            ui.close();
        }
        super::lane_menu::grid_section(ui, state);
    });

    let shown = dragged.or_else(|| timeline.loop_brace.map(|b| (b.start, b.end)));
    let Some((start, end)) = shown else { return };
    let enabled = timeline.loop_brace.is_none_or(|b| b.enabled) || state.gesture.loop_brace().is_some();
    let (left, right) = (x_of(start).round(), x_of(end).round());
    // Held to the row, a little past each side, so the ends cut off there lie outside it: zoomed
    // in, the brace's ends are thousands of points away, and a bar drawn (and its artwork
    // sliced) out to them lost precision and flickered as the view zoomed.
    let reach = (row.left() - 8.0, row.right() + 8.0);
    if right < reach.0 || left > reach.1 {
        return;
    }
    let (left, right) = (left.max(reach.0), right.min(reach.1));
    // `loop-region` styles the bar, `[checked]` while looping is on; `height` is its thickness
    // and `loop-region` (`.on` while on) its artwork, nine-sliced when the SVG says so.
    let el = crate::kit::element::LOOP_REGION.attr(crate::kit::element::Checked, enabled).enter();
    let thickness = el.thickness_or(LOOP_BAR).clamp(1.0, row.height());
    let bar = Rect::from_min_max(
        Pos2::new(left, row.center().y - thickness / 2.0),
        Pos2::new(right.max(left + 1.0), row.center().y + thickness / 2.0),
    );
    // Its fill and its edge (and its artwork's `currentColor`, its `color`) are the sheet's, lit
    // or not (`[checked]`).
    let (fill, edge) = (el.background(), el.color());
    let state = if enabled { crate::kit::skin::State::On } else { crate::kit::skin::State::Normal };
    if !crate::kit::skin::paint_as(&el, &painter, bar, "loop-region", state, edge) {
        let authored = el.style().is_some_and(|c| c.authored.border || c.border_width > 0.0);
        el.paint_with(&painter, bar, crate::kit::element::Native { radius: 0.0, fill });
        if !authored {
            painter.rect_stroke(bar, 0.0, theme::hairline(edge), StrokeKind::Inside);
        }
    }
}

/// The Back to arrangement glyph: an arrow curving over the top from the right to the left, its
/// head pointing down the way the curve arrives — the launch returns to the arrangement it left.
pub(super) fn back_glyph(painter: &egui::Painter, rect: Rect, color: Color32) {
    let stroke = egui::Stroke::new(1.1, color);
    let r = rect.height() * 0.42;
    let cx = rect.center().x;
    let cy = rect.top() + (rect.height() + r) / 2.0;
    let mut points = Vec::with_capacity(9);
    for step in 0u32..=8 {
        let angle = std::f32::consts::PI * (1.0 - step as f32 / 8.0);
        points.push(Pos2::new(cx + r * angle.cos(), cy - r * angle.sin()));
    }
    painter.add(egui::Shape::line(points, stroke));
    // The head at the left end, opening against the curve's arrival: pointing down.
    let tip = Pos2::new(cx - r, cy);
    painter.add(egui::Shape::line(vec![tip + Vec2::new(-2.6, -3.2), tip, tip + Vec2::new(2.6, -3.2)], stroke));
}
