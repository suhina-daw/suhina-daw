// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The question an edit of a frozen track asks (`docs/spec/track-freeze.md` › A frozen track in the
//! app).

use egui::{Align2, Id, Key, Rect, Ui, Vec2};

use super::project_dialog::{CloseChoice, LINE, panel};
use crate::kit::theme::{self, PAD};
use crate::kit::{dialog, widgets};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Unfreeze,
    Cancel,
}

impl CloseChoice for Choice {
    fn close() -> Self {
        Self::Cancel
    }
}

pub(super) fn show(ui: &Ui, area: Rect, name: &str) -> Option<Choice> {
    let style_class = dialog::enter("unfreeze");
    crate::kit::floating::area(ui.ctx(), Id::unique("unfreeze-prompt"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            let mut styled = style_class.ui(ui);
            let ui = &mut *styled;
            ui.set_min_size(area.size());
            let mut closed = None;
            let size = Vec2::new(400.0, 2.0 * LINE + PAD + dialog::BUTTON_HEIGHT);
            let content = panel(ui, &style_class, area, size, "Unfreeze the track?", &mut closed);
            let painter = ui.painter_at(area);
            let line = Rect::from_min_size(content.min, Vec2::new(content.width(), LINE));
            let says =
                [format!("{name} is frozen."), "Its clips and devices are locked until it is unfrozen.".to_owned()];
            for (index, text) in says.iter().enumerate() {
                widgets::text_in(
                    &painter,
                    line.translate(Vec2::new(0.0, index as f32 * LINE)),
                    Align2::LEFT_CENTER,
                    text,
                    theme::ui_font(theme::TEXT_SMALL),
                    crate::kit::element::name_ink(),
                );
            }
            let clicked = dialog::actions(
                ui,
                &painter,
                content,
                &[
                    dialog::Action::new("Cancel", "Keep the track frozen"),
                    dialog::Action::new("Unfreeze", "Unfreeze the track"),
                ],
            );
            match clicked {
                Some(1) => Some(Choice::Unfreeze),
                Some(0) => Some(Choice::Cancel),
                _ if ui.input(|i| i.key_pressed(Key::Escape)) => Some(Choice::Cancel),
                _ => closed,
            }
        })
        .inner
}
