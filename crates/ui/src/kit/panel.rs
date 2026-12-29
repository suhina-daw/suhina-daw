// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A manager's content box, shared by the plug-in manager, Missing files and Export audio.
//! Compose optional side panes around the table in order of importance. If a pane would
//! crowd the table, the view can show its contents separately (Export's Settings tab).

use egui::{Align2, Color32, Painter, Rect, Ui, Vec2, pos2};

use super::{theme, widgets};

/// The manager's colors, every one from the style sheet: words by how much they stand out
/// (`label` and its kinds), the fills the app paints for itself (`app-fill`), a row's when picked
/// or under the pointer (`list-row`) and the lines between rows (`separator[kind="row"]`, a
/// `button`'s `border-color`). Read once a frame where the manager is painted, so its region's
/// variables reach them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Inks {
    pub primary: Color32,
    pub secondary: Color32,
    pub hint: Color32,
    pub value: Color32,
    pub accent: Color32,
    pub error: Color32,
    /// A plug-in that is ready: `label[kind="ok"]`.
    pub ok: Color32,
    /// A file that needs attention: `label[kind="warning"]`.
    pub warning: Color32,
    /// Words on a lit fill, such as a switch's knob: `label[kind="inverse"]`.
    pub inverse: Color32,
    pub line: Color32,
    pub strong_line: Color32,
    pub window: Color32,
    pub control: Color32,
    pub picked: Color32,
    pub hovered: Color32,
}

impl Inks {
    pub fn read(row_kind: &str) -> Self {
        use crate::kit::element::{self as el, BUTTON, LABEL, LIST_ROW, Selected};
        let row = || LIST_ROW.attribute("kind", row_kind);
        Self {
            primary: el::name_ink(),
            secondary: el::caption_ink(),
            hint: el::hint_ink(),
            value: el::value_ink(),
            accent: el::accent_ink(),
            error: el::error_ink(),
            ok: LABEL.attribute("kind", "ok").look().color(),
            warning: LABEL.attribute("kind", "warning").look().color(),
            inverse: LABEL.attribute("kind", "inverse").look().color(),
            line: el::row_line(),
            strong_line: BUTTON.look().border(),
            window: el::app_fill("window"),
            control: el::app_fill("control"),
            picked: row().attr(Selected, true).look().background(),
            hovered: row().pointer(true, false, false).look().background(),
        }
    }
}

impl Inks {
    pub fn heading(&self, painter: &Painter, rect: Rect, text: &str) {
        widgets::text_in(
            painter,
            rect,
            Align2::LEFT_CENTER,
            &text.to_uppercase(),
            theme::ui_font(theme::TEXT_TINY),
            self.hint,
        );
    }
}

pub(crate) struct Parts {
    pub top: Rect,
    pub sidebar: Option<Rect>,
    pub middle: Rect,
    pub detail: Option<Rect>,
    pub status: Rect,
    min_width: f32,
}

impl Parts {
    pub fn new(inner: Rect, top: f32, status: f32, min_width: f32) -> Self {
        let top = Rect::from_min_size(inner.min, Vec2::new(inner.width(), top.min(inner.height())));
        let status = Rect::from_min_max(pos2(inner.left(), (inner.bottom() - status).max(top.bottom())), inner.max);
        let middle = Rect::from_min_max(pos2(inner.left(), top.bottom()), pos2(inner.right(), status.top()));
        Self { top, status, middle, sidebar: None, detail: None, min_width }
    }

    pub fn sidebar(mut self, width: f32) -> Self {
        if self.middle.width() >= width + self.min_width {
            self.sidebar = Some(Rect::from_min_size(self.middle.min, Vec2::new(width, self.middle.height())));
            self.middle.min.x += width;
        }
        self
    }

    pub fn inspector(mut self, width: f32) -> Self {
        if self.middle.width() >= width + self.min_width {
            self.detail =
                Some(Rect::from_min_max(pos2(self.middle.right() - width, self.middle.top()), self.middle.max));
            self.middle.max.x -= width;
        }
        self
    }

    pub fn lines(&self, painter: &Painter, ink: Color32) {
        let line = theme::hairline(ink);
        painter.hline(self.top.x_range(), self.top.bottom() - 0.5, line);
        painter.hline(self.status.x_range(), self.status.top() + 0.5, line);
        if let Some(sidebar) = self.sidebar {
            painter.vline(sidebar.right() - 0.5, sidebar.y_range(), line);
        }
        if let Some(detail) = self.detail {
            painter.vline(detail.left() + 0.5, detail.y_range(), line);
        }
    }
}

/// A separately scrolling pane. Keep the title, status and neighboring panes in place.
/// A minimum width makes every control reachable on a narrow window.
pub(crate) fn pane(ui: &mut Ui, area: Rect, id: &str, min_width: f32, show: impl FnOnce(&mut Ui)) {
    if !area.is_positive() {
        return;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(area));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
    egui::ScrollArea::both().auto_shrink([false, false]).show(&mut child, |ui| {
        let width = (area.width() - 10.0).max(min_width);
        ui.set_width(width);
        show(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn side_panes_keep_the_table_accessible() {
        let parts = |width| {
            Parts::new(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 460.0)), 40.0, 44.0, 300.0)
                .sidebar(120.0)
                .inspector(180.0)
        };
        assert!(parts(419.0).sidebar.is_none());
        assert!(parts(599.0).detail.is_none());
        assert_eq!(parts(600.0).middle.size(), Vec2::new(300.0, 376.0));
        assert_eq!(parts(600.0).status.top(), 416.0);
    }
}
