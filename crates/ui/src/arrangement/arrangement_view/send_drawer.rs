// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One open send list per Arrangement. A return presents the same sends by source.

use super::*;

const STEP: f32 = 23.0;
const PAGE: usize = 3;

#[derive(Debug, Default)]
pub(super) struct Drawer {
    requested: Option<TrackId>,
    // Freeze the geometry until the next pass, even if a button is clicked mid-layout.
    shown: Option<TrackId>,
    offset: usize,
    routes: Vec<(usize, usize)>,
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
        if !self.routes.is_empty() {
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
        STEP * ((count - self.offset).min(PAGE) + usize::from(count > PAGE)) as f32
    }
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
    if !from && (!state.send_panel || lane.sends.is_empty() || lane.folder) {
        return;
    }
    let track = lane.track;
    let id = Id::unique(("arrangement-sends", track.0));
    let open = state.send_drawer.shown == Some(track);
    let count = if from {
        let Some(&count) = state.send_drawer.incoming_counts.get(&track) else { return };
        count
    } else {
        lane.sends.iter().filter(|s| active(s)).count()
    };
    let title = if from { "From" } else { "Sends" };
    // Reserve the editable text and any leading icons before taking a button slot.
    let type_icon = lane.kind == ColumnKind::Track && (lane.plays_notes || lane.plays_audio);
    let room = name.width() - 48.0 - 19.0 * (usize::from(type_icon) + usize::from(lane.frozen.is_some())) as f32;
    if room >= 24.0 || (open && name.width() >= 46.0) {
        let mut at = *name;
        let wide = room >= 71.0;
        at.min.x = at.right() - if wide { 68.0 } else { 21.0 };
        name.max.x = at.left() - 3.0;
        let caption = if wide { format!("{title} {count}") } else { count.to_string() };
        if at.intersects(visible)
            && button(ui, painter, at.intersect(visible), id, &caption, format!("{title} on {}", lane.name), Some(open))
        {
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
    painter.rect_filled(panel, 0.0, fill);
    let offset = state.send_drawer.offset;
    let len = state.send_drawer.routes.len();
    let paged = len > PAGE;
    let row = |i: usize| {
        Rect::from_min_size(
            Pos2::new(panel.left() + 5.0, top + STEP * i as f32 + 2.0),
            Vec2::new(panel.width() - 10.0, STEP - 4.0),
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
        let mut field = at;
        field.min.x = at.center().x;
        let mut label = at;
        label.max.x = field.left() - 4.0;
        let text = if from { &source.name } else { &send.name };
        widgets::text_in(painter, label, Align2::LEFT_CENTER, text, theme::ui_font(11.0), theme::text_on(fill));
        ui.interact(label.intersect(clip), id.with(("label", i)), Sense::hover()).on_hover_text(text);
        send_knob(ui, painter, field, clip, source, send, id.with(source.track.0), state, fill, actions);
    }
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
