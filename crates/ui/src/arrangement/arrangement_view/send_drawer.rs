// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One open send list per Arrangement. A return presents the same sends by source.

use super::*;

const STEP: f32 = 23.0;
const PAGE: usize = 3;
/// The width of the mark that opens a list.
const MARK: f32 = 28.0;

/// How wide the mark is on an FX track that fewer than ten tracks send to: its row is short.
const FX_MARK: f32 = 22.0;
/// How far in a list's rows start, past the track's color and its meter.
const INDENT: f32 = 24.0;

#[derive(Debug, Default)]
pub(super) struct Drawer {
    requested: Option<TrackId>,
    // Freeze the geometry until the next pass, even if a button is clicked mid-layout.
    shown: Option<TrackId>,
    offset: usize,
    routes: Vec<(usize, usize)>,
    /// The list ends with the row that adds a send.
    adds: bool,
    incoming_counts: HashMap<TrackId, usize>,
}

fn active(send: &crate::interaction::grid::SendKnob) -> bool {
    send.level_db.is_finite() && send.level_db > widgets::SEND_RANGE.0
}

fn incoming(lane: &Lane) -> bool {
    lane.kind == ColumnKind::Return
}

impl Drawer {
    pub(super) fn prepare(&mut self, timeline: &Timeline, panel: bool) {
        self.routes.clear();
        // Count each route once, independent of how many returns are visible.
        self.incoming_counts.clear();
        for send in timeline.lanes.iter().flat_map(|lane| &lane.sends) {
            let count = self.incoming_counts.entry(send.target).or_default();
            if active(send) {
                *count += 1;
            }
        }
        self.shown = None;
        let Some(track) = self.requested else { return };
        let Some((index, lane)) = timeline.lanes.iter().enumerate().find(|(_, l)| l.track == track) else {
            self.requested = None;
            return;
        };
        if incoming(lane) {
            for (i, source) in timeline.lanes.iter().enumerate() {
                if let Some(j) = source.sends.iter().position(|s| s.target == track) {
                    self.routes.push((i, j));
                }
            }
        } else if panel {
            self.routes.extend((0..lane.sends.len()).map(|j| (index, j)));
        }
        // Under the sends a track has, a row to add one from.
        self.adds = panel && !incoming(lane);
        if self.adds || !self.routes.is_empty() {
            self.shown = Some(track);
            if self.offset >= self.routes.len() {
                self.offset = 0;
            }
        }
    }

    pub(super) fn height(&self, track: TrackId) -> f32 {
        if self.shown != Some(track) {
            return 0.0;
        }
        let count = self.routes.len();
        let rows = count.saturating_sub(self.offset).min(PAGE) + usize::from(count > PAGE) + usize::from(self.adds);
        STEP * rows as f32
    }
}

/// The quiet mark at the end of the name's row that opens the list: an arrow out of the track (into
/// it, on a return) and how many sends it has. It has no box of its own until it is pointed at or
/// open, so the names stay what is read down the headers. Returns whether it was clicked.
#[allow(clippy::too_many_arguments)]
fn mark(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    visible: Rect,
    id: Id,
    lane: &Lane,
    title: &str,
    count: usize,
    open: bool,
    fill: Color32,
) -> bool {
    let label = format!("{title} on {}", lane.name);
    let hint = match (incoming(lane), count) {
        (true, 0) => "No track sends here. Click for the tracks".to_owned(),
        (true, 1) => "1 track sends here. Click for its level".to_owned(),
        (true, n) => format!("{n} tracks send here. Click for their levels"),
        (false, _) => {
            let up: Vec<String> =
                lane.sends.iter().map(|s| format!("{} {}", s.name, widgets::format_db(s.level_db))).collect();
            if up.is_empty() { "No sends. Click to add one".to_owned() } else { up.join("\n") }
        }
    };
    let response = widgets::button_area(ui, rect.intersect(visible), id, label).on_hover_text(hint);
    let el = crate::kit::element::BUTTON
        .attribute("kind", "sends")
        .response(&response)
        .attr(crate::kit::element::Checked, open)
        .enter();
    let ink = theme::text_on(fill);
    let hover = widgets::hover(ui, &response);
    let accent = crate::kit::element::DEVICE_LIST.look().accent();
    let face = if open { 0.16 } else { 0.12 * hover };
    if face > 0.0 {
        painter.rect_filled(rect, 3.0, motion::mix(fill, if open { accent } else { ink }, face));
    }
    if response.has_focus() {
        painter.rect_stroke(rect, 3.0, theme::hairline(el.accent()), egui::StrokeKind::Inside);
    }
    let quiet = if count == 0 { 0.55 } else { 0.75 };
    // Open, in the accent where it reads on the header, whatever color that has.
    let accent_reads = theme::contrast(accent, motion::mix(fill, accent, face)) >= 3.0;
    let ink = if open {
        if accent_reads { accent } else { ink }
    } else {
        motion::mix(fill, ink, quiet + (1.0 - quiet) * hover)
    };
    // The arrow: up and out of the track, or down and into a return.
    let center = Pos2::new(rect.left() + 9.0, rect.center().y);
    let (from, to) = (center + Vec2::new(-3.0, 3.0), center + Vec2::new(3.0, -3.0));
    let (tail, tip) = if incoming(lane) { (to, from) } else { (from, to) };
    let back = (tail - tip) / 6.0 * 4.5;
    let stroke = egui::Stroke::new(1.2, ink);
    painter.line_segment([tail, tip], stroke);
    painter.line_segment([tip, tip + Vec2::new(back.x, 0.0)], stroke);
    painter.line_segment([tip, tip + Vec2::new(0.0, back.y)], stroke);
    if count > 0 {
        let text = Rect::from_min_max(
            Pos2::new(center.x + 6.0, rect.top()),
            Pos2::new(rect.right() - if rect.width() < MARK { 1.0 } else { 3.0 }, rect.bottom()),
        );
        let font = theme::mono_font(theme::TEXT_SMALL);
        widgets::text_in(painter, text, Align2::RIGHT_CENTER, &count.to_string(), font, ink);
    }
    response.clicked()
}

fn button(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: Id,
    caption: &str,
    label: String,
    disclosure: Option<bool>,
) -> bool {
    let open = disclosure == Some(true);
    let response = widgets::button_area(ui, rect, id, label.clone()).on_hover_text(label);
    let el = crate::kit::element::BUTTON.response(&response).attr(crate::kit::element::Checked, open).enter();
    let accent = crate::kit::element::DEVICE_LIST.look().accent();
    let fill = if open { motion::mix(el.background(), accent, 0.24) } else { el.background() };
    widgets::track_button_face(painter, rect, &el, &response, fill);
    let mut text = rect;
    if disclosure.is_some() {
        widgets::chevron(painter, Pos2::new(rect.right() - 7.0, rect.center().y), open, accent);
        text.max.x -= 12.0;
        if open {
            painter.hline(rect.x_range(), rect.bottom() - 0.5, theme::hairline(accent));
        }
    }
    if text.is_positive() {
        widgets::text_in(painter, text, Align2::CENTER_CENTER, caption, theme::ui_font(11.0), el.color());
    }
    response.clicked()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ui: &Ui,
    painter: &egui::Painter,
    header: Rect,
    visible: Rect,
    name: &mut Rect,
    lane: &Lane,
    timeline: &Timeline,
    state: &mut ArrangementViewState,
    fill: Color32,
    actions: &mut Vec<Action>,
) {
    let from = incoming(lane);
    if !from && (!state.send_panel || lane.folder) {
        return;
    }
    let track = lane.track;
    let id = Id::unique(("arrangement-sends", track.0));
    let open = state.send_drawer.shown == Some(track);
    let count = if from {
        let Some(&count) = state.send_drawer.incoming_counts.get(&track) else { return };
        count
    } else {
        lane.sends.len()
    };
    let title = if from { "From" } else { "Sends" };
    // Reserve the editable text and any leading icons before taking a button slot.
    let type_icon = lane.kind == ColumnKind::Track && (lane.plays_notes || lane.plays_audio);
    let room = name.width() - 48.0 - 19.0 * (usize::from(type_icon) + usize::from(lane.frozen.is_some())) as f32;
    let width = if from && count < 10 { FX_MARK } else { MARK };
    // On an FX track the mark is there when the whole name leaves it room: a low row's name comes first,
    // whole and clicked to select the track, and the row opened with its arrow has both.
    let fits = from && {
        let text = painter.layout_no_wrap(lane.name.clone(), theme::ui_font(theme::TEXT), Color32::WHITE);
        open || name.width() >= text.size().x + 3.0 + width
    };
    if fits || room >= 24.0 || (open && name.width() >= 46.0) {
        let at = Rect::from_min_max(Pos2::new(name.right() - width, name.top()), name.max);
        name.max.x = at.left() - 3.0;
        if at.intersects(visible) && mark(ui, painter, at, visible, id, lane, title, count, open, fill) {
            state.send_drawer.requested = (!open).then_some(track);
            state.send_drawer.offset = 0;
            ui.ctx().request_repaint();
        }
    }
    if !open {
        return;
    }
    let bottom = header.bottom() + 1.0 + state.below(track, timeline);
    let top = bottom - state.send_drawer.height(track);
    let panel = Rect::from_x_y_ranges(header.x_range(), top..=bottom);
    let clip = visible.intersect(panel);
    if !clip.is_positive() {
        return;
    }
    let painter = &painter.with_clip_rect(clip);
    // A shade darker than the header it belongs to, with the track's color down its edge.
    let fill = motion::mix(fill, Color32::BLACK, 0.18);
    painter.rect_filled(panel, 0.0, fill);
    painter.rect_filled(panel.with_max_x(panel.left() + COLOR_BAND), 0.0, rgb(lane.color));
    let offset = state.send_drawer.offset;
    let len = state.send_drawer.routes.len();
    let paged = len > PAGE;
    let row = |i: usize| {
        Rect::from_min_size(
            Pos2::new(panel.left() + INDENT, top + STEP * i as f32 + 2.0),
            Vec2::new(panel.width() - INDENT - 6.0, STEP - 3.0),
        )
    };
    if paged {
        let bar = row(0);
        let mut next = offset;
        for (i, text, to) in [(0, "Previous", offset.saturating_sub(PAGE)), (1, "Next", offset + PAGE)] {
            let mut at = bar;
            if i == 0 {
                at.max.x = bar.center().x - 1.0;
            } else {
                at.min.x = bar.center().x + 1.0;
            }
            if at.intersects(clip)
                && button(
                    ui,
                    painter,
                    at.intersect(clip),
                    id.with(i),
                    text,
                    format!("{text} sends on {}", lane.name),
                    None,
                )
                && to < len
            {
                next = to;
            }
        }
        if next != offset {
            state.send_drawer.offset = next;
            ui.ctx().request_repaint();
        }
    }
    for i in 0..PAGE {
        let Some(&(source, index)) = state.send_drawer.routes.get(offset + i) else { break };
        let Some(source) = timeline.lanes.get(source) else { continue };
        let Some(send) = source.sends.get(index) else { continue };
        let at = row(i + usize::from(paged));
        if !at.intersects(clip) {
            continue;
        }
        // The other end's name and color, and the level.
        let (text, color) = if from { (&source.name, source.color) } else { (&send.name, send.color) };
        let row = Some((text.as_str(), rgb(color)));
        send_knob(ui, painter, at, clip, source, send, row, id.with(source.track.0), state, fill, actions);
    }
    if !from {
        let at = row(len.saturating_sub(offset).min(PAGE) + usize::from(paged));
        add_row(ui, painter, at, clip, id, lane, timeline, &state.selected_tracks, fill, actions);
    }
}

/// The last row of a track's list: opens what the track can send to.
#[allow(clippy::too_many_arguments)]
fn add_row(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    clip: Rect,
    id: Id,
    lane: &Lane,
    timeline: &Timeline,
    selection: &[TrackId],
    fill: Color32,
    actions: &mut Vec<Action>,
) {
    let at = rect.intersect(clip);
    if !at.is_positive() {
        return;
    }
    let response = widgets::button_area(ui, at, id.with("add"), format!("Add a send to {}", lane.name));
    let hover = widgets::hover(ui, &response);
    let ink = theme::text_on(fill);
    if hover > 0.0 {
        painter.rect_filled(rect, 5.0, motion::mix(fill, ink, 0.12 * hover));
    }
    let text = rect.shrink2(Vec2::new(8.0, 0.0));
    let ink = motion::mix(fill, ink, 0.7 + 0.3 * hover);
    widgets::text_in(painter, text, Align2::LEFT_CENTER, "+ Add send", theme::ui_font(11.0), ink);
    egui::Popup::menu(&response).show(|ui| {
        ui.set_min_width(140.0);
        let of = crate::interaction::outputs::SendsOf { track: lane.track, sends: &lane.sends, selection };
        crate::interaction::outputs::send_list(ui, &of, &timeline.send_targets, actions);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_keeps_the_return_list_and_uses_the_same_sends() {
        let timeline = Timeline::build(&crate::demo::demo_project(), None);
        let source = timeline.lanes.iter().find(|l| !l.sends.is_empty()).unwrap();
        let mut drawer = Drawer { requested: Some(source.track), ..Drawer::default() };
        drawer.prepare(&timeline, true);
        assert!(drawer.height(source.track) > 0.0);
        let first = drawer.routes[0];
        drawer.prepare(&timeline, false);
        assert_eq!(drawer.height(source.track), 0.0);
        drawer.requested = Some(source.sends[0].target);
        drawer.prepare(&timeline, false);
        assert!(drawer.routes.contains(&first));
        assert!(drawer.height(source.sends[0].target) <= STEP * 4.0);
        drawer.offset = usize::MAX;
        drawer.prepare(&timeline, false);
        assert_eq!(drawer.offset, 0);
    }
}
