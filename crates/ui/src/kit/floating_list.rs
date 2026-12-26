// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A keyboard-driven list floating in the middle of the window, as the project switcher
//! (Ctrl+Tab) shows it. Up and Down move the lit row and go no further while
//! it is open (#681); a click on a row chooses it.

use egui::{Context, Id, Rect, Ui, Vec2};

use crate::kit::theme;

/// One row: the text shown (it may have a second line), a short tag drawn at its right edge
/// (a plug-in's format), and the name assistive tools and tests read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    pub tag: Option<String>,
    pub label: String,
    /// Whether a right-click on the row opens the palette's row menu.
    pub menu: bool,
}

/// What the list did this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// The row clicked, if any.
    pub clicked: Option<usize>,
    /// Where the list is on screen, to tell a click outside it.
    pub rect: Rect,
    /// Where an open row's right-click menu is on screen, if one is open.
    pub menu_rect: Option<Rect>,
    /// A row's right-click menu closed this frame.
    pub menu_closed: bool,
}

/// How the list looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub width: f32,
    pub row_height: f32,
    /// How many rows show at once; the rest scroll.
    pub visible_rows: usize,
    /// Whether the list keeps the height of `visible_rows` with fewer rows, so the panel does
    /// not change size as a search narrows; otherwise it shrinks to its rows.
    pub fixed_height: bool,
}

/// Takes the presses of Down and Up out of this frame's input, so nothing behind the list moves
/// with them, and returns how many there were of each.
pub fn take_arrow_moves(ctx: &Context) -> (usize, usize) {
    ctx.input_mut(|i| {
        let mut moves = (0usize, 0usize);
        i.events.retain(|event| match event {
            egui::Event::Key { key: egui::Key::ArrowDown, pressed: true, .. } => {
                moves.0 += 1;
                false
            }
            egui::Event::Key { key: egui::Key::ArrowUp, pressed: true, .. } => {
                moves.1 += 1;
                false
            }
            _ => true,
        });
        moves
    })
}

/// The row `down` presses of Down and `up` of Up lead to from `picked`, wrapping around a list
/// of `count` rows; 0 when the list is empty.
pub fn step(picked: usize, count: usize, down: usize, up: usize) -> usize {
    if count == 0 {
        return 0;
    }
    (picked % count + down % count + count - up % count) % count
}

/// Draws the list in the middle of the window, above everything else: `heading` first (a label,
/// a text field), then the rows, `picked` lit, then `footer` (buttons that filter the rows).
/// `follow` scrolls the lit row into view (after a move).
#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &Context,
    id: Id,
    look: Look,
    heading: impl FnOnce(&mut Ui),
    footer: impl FnOnce(&mut Ui),
    rows: &[Row],
    picked: Option<usize>,
    follow: bool,
    mut row_menu: impl FnMut(&mut Ui, usize),
) -> Shown {
    let mut clicked = None;
    let mut menu_rect = None;
    let mut menu_closed = false;
    let shown = crate::kit::floating::area(ctx, id, crate::kit::floating::Kind::Popup)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(look.width);
                ui.set_max_width(look.width);
                heading(ui);
                let spacing = ui.spacing().item_spacing.y;
                let height = (look.row_height + spacing) * look.visible_rows.max(1) as f32;
                // `list-row[kind="floating"]` (`[selected]` for the picked one): its fill and its
                // `color`, and the tags' hint.
                use super::element::{LIST_ROW, Selected};
                let hint = super::element::hint_ink();
                egui::ScrollArea::vertical()
                    .id_salt(id.with("rows"))
                    .max_height(height)
                    .auto_shrink([false, !look.fixed_height])
                    .show(ui, |ui| {
                        for (place, row) in rows.iter().enumerate() {
                            let lit = picked == Some(place);
                            let (rect, response) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width().max(look.width), look.row_height),
                                egui::Sense::click(),
                            );
                            let label = row.label.clone();
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(egui::Role::Button, true, lit, label.clone())
                            });
                            // `list-row[kind="floating"]`: its fill while picked and under the pointer.
                            let row_look =
                                LIST_ROW.attribute("kind", "floating").attr(Selected, lit).response(&response).look();
                            let fill = row_look.background();
                            ui.painter().rect_filled(rect, 2.0, fill);
                            let words = rect.shrink2(Vec2::new(4.0, 0.0));
                            let ink = row_look.color();
                            paint_words(ui.painter(), words, &row.text, ink, hint);
                            if let Some(tag) = &row.tag {
                                ui.painter().text(
                                    response.rect.right_center() - Vec2::new(10.0, 0.0),
                                    egui::Align2::RIGHT_CENTER,
                                    tag,
                                    egui::FontId::proportional(theme::TEXT_SMALL),
                                    hint,
                                );
                            }
                            if lit && follow {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() {
                                clicked = Some(place);
                            }
                            if row.menu {
                                let menu_key = id.with(("menu-open", place));
                                let was_open = ui.ctx().data(|d| d.get_temp::<bool>(menu_key)).unwrap_or(false);
                                let popup = egui::Popup::context_menu(&response)
                                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                    .show(|ui| row_menu(ui, place));
                                if let Some(popup) = &popup {
                                    menu_rect = Some(popup.response.rect);
                                }
                                let open = popup.is_some();
                                if was_open && !open {
                                    menu_closed = true;
                                }
                                ui.ctx().data_mut(|d| d.insert_temp(menu_key, open));
                            }
                        }
                    });
                footer(ui);
            });
        });
    Shown { clicked, rect: shown.response.rect, menu_rect, menu_closed }
}

#[cfg(test)]
#[path = "floating_list_tests.rs"]
mod tests;

/// A row's words in `rect`: the first line in `ink`, and a second line, when the text has one
/// (a quick-add item's kind, a project's folder), under it in `hint`, smaller. Each line is laid
/// out on its own: a line break inside one single-line layout is drawn as a missing glyph.
fn paint_words(painter: &egui::Painter, rect: Rect, text: &str, ink: egui::Color32, hint: egui::Color32) {
    let (first, second) = match text.split_once('\n') {
        Some((first, second)) => (first, Some(second.lines().next().unwrap_or_default())),
        None => (text, None),
    };
    let first_font = egui::FontId::proportional(theme::TEXT);
    let Some(second) = second else {
        super::widgets::text_in(painter, rect, egui::Align2::LEFT_CENTER, first, first_font, ink);
        return;
    };
    let middle = rect.center().y;
    let gap = 1.0;
    let upper = Rect::from_min_max(rect.min, egui::pos2(rect.right(), middle - gap));
    let lower = Rect::from_min_max(egui::pos2(rect.left(), middle + gap), rect.max);
    super::widgets::text_in(painter, upper, egui::Align2::LEFT_BOTTOM, first, first_font, ink);
    let second_font = egui::FontId::proportional(theme::TEXT_SMALL);
    super::widgets::text_in(painter, lower, egui::Align2::LEFT_TOP, second, second_font, hint);
}
