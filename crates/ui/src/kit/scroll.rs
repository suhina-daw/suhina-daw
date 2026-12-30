// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The scroll bars of a view that lays its own contents out. A list built from `ui.interact` rows
//! at offsets it keeps (the browser's rows, so that only the visible ones are made), or the
//! Launcher's and the Arrangement's tracks, has no [`egui::ScrollArea`] around it, so it gets the
//! bars of one here: the same bars as every scroll area in the window (a device's panel, the
//! settings), which are dragged, clicked in their track and hovered like theirs (issue #867). A bar
//! only painted would show where the view is and take no pointer.

use std::hash::Hash;

use egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use egui::{Pos2, Rect, Ui, UiBuilder, Vec2};

/// How wide a bar is on a touch screen, where a finger has to hit it.
const TOUCH_BAR: f32 = 18.0;

/// Gives `area`, whose content is `content` points tall and scrolled `offset` points down, a
/// vertical scroll bar on its right edge while the content is taller than it, and writes back
/// the offset the bar moved it to ([`bars`]).
pub fn vertical_bar(ui: &mut Ui, area: Rect, id_salt: impl Hash + std::fmt::Debug, content: f32, offset: &mut f32) {
    let mut both = Vec2::new(0.0, *offset);
    bars(ui, area, id_salt, Vec2::new(0.0, content), &mut both);
    *offset = both.y;
}

/// Gives `area`, whose content is `content` in size and scrolled by `offset`, a scroll bar along its
/// bottom while the content is wider than it and one on its right edge while it is taller, and
/// writes back the offset they moved it to.
///
/// Call it after the view's contents, so the bars are on top of them where they meet and take the
/// pointer there; a move shows on the next frame, which it asks for. The wheel stays the view's
/// own: the bars do not take it, so the view keeps any rule it has for the wheel. Under a mouse
/// they show as every bar in the window does, while the pointer is over the area; once the window
/// has been touched they are always there, and wide enough for a finger.
pub fn bars(ui: &mut Ui, area: Rect, id_salt: impl Hash + std::fmt::Debug, content: Vec2, offset: &mut Vec2) {
    if !area.is_positive() {
        return;
    }
    let most = (content - area.size()).max(Vec2::ZERO);
    *offset = offset.clamp(Vec2::ZERO, most);
    if most == Vec2::ZERO {
        return;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt(id_salt));
    // The view keeps its offset inside its contents itself. egui would spring back from the end the
    // contents had a frame ago, which pulls a view that zooms or grows away from where it was put.
    child.spacing_mut().scroll.kinetic.rubber_band = false;
    if ui.input(|i| i.has_touch_screen()) {
        let scroll = &mut child.spacing_mut().scroll;
        scroll.bar_width = scroll.bar_width.max(TOUCH_BAR);
        scroll.floating_width = scroll.floating_width.max(TOUCH_BAR);
        scroll.handle_min_length = scroll.handle_min_length.max(2.0 * TOUCH_BAR);
        scroll.dormant_background_opacity = scroll.active_background_opacity;
        scroll.dormant_handle_opacity = scroll.active_handle_opacity;
    }
    let output = egui::ScrollArea::new([most.x > 0.0, most.y > 0.0])
        .id_salt("list-scroll-bar")
        .auto_shrink([false, false])
        // egui makes a scroll area at least 64 points each way: a lower view would end too early.
        .min_scrolled_width(0.0)
        .min_scrolled_height(0.0)
        .scroll_source(ScrollSource::SCROLL_BAR)
        .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
        .scroll_offset(*offset)
        .show_viewport(&mut child, |ui, _| {
            // Room for the content, nothing in it: what it shows is the view's own.
            ui.set_min_size(Vec2::new(
                if most.x > 0.0 { content.x } else { 0.0 },
                if most.y > 0.0 { content.y } else { 0.0 },
            ));
        });
    let moved = output.state.unclamped_offset().clamp(Vec2::ZERO, most);
    // Less than this is the rounding of a long timeline's width, not a move of the bar.
    if (moved - *offset).abs().max_elem() > 0.1 {
        *offset = moved;
        ui.ctx().request_repaint();
    }
}

/// A finger on a touch screen that moves a view: it has no wheel to scroll with, so its drag from an
/// empty spot does it.
///
/// It is the finger's from the press that began it to the end of that press, and only while the view
/// is drawn: a view hidden meanwhile lets go, so a later press is never taken for it.
#[derive(Debug, Clone, Copy, Default)]
pub struct FingerPan {
    /// Where the finger was when the view last followed it, and in which frame.
    held: Option<(Pos2, u64)>,
}

impl FingerPan {
    /// Whether the drag that starts now is a finger's, which then moves the view where a mouse's
    /// would draw a selection rectangle.
    pub fn starts(&mut self, ui: &Ui, response: &egui::Response) -> bool {
        if !response.drag_started_by(egui::PointerButton::Primary) {
            return false;
        }
        // From where it went down: the way it went before it counted as a drag is the view's too.
        let Some(from) = ui.input(|i| i.pointer.press_origin().filter(|_| i.any_touches())) else {
            return false;
        };
        if self.held.is_none() {
            self.held = Some((from, ui.ctx().cumulative_frame_nr()));
            ui.ctx().request_repaint();
        }
        true
    }

    /// How far the finger went since the last frame, the frame it is lifted in included. Call it in
    /// every frame that draws the view, before its contents are placed.
    pub fn moved(&mut self, ui: &Ui) -> Vec2 {
        let Some((from, seen)) = self.held.take() else {
            return Vec2::ZERO;
        };
        let now = ui.ctx().cumulative_frame_nr();
        let (down, pressed, released, at) = ui.input(|i| {
            let pointer = &i.pointer;
            (pointer.primary_down(), pointer.primary_pressed(), pointer.primary_released(), pointer.interact_pos())
        });
        // A frame without the view, or another press: no longer this finger.
        if seen + 1 < now || pressed || !(down || released) {
            return Vec2::ZERO;
        }
        let at = at.unwrap_or(from);
        if down {
            self.held = Some((at, now));
        }
        at - from
    }
}

#[cfg(test)]
#[path = "scroll_tests.rs"]
mod tests;
