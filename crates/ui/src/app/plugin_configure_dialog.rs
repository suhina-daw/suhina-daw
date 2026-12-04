// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The parameter manager a plug-in device's Configure button opens: every parameter the plug-in
//! lists, filtered by a library sidebar and a search, in a table like the plug-in manager's, with
//! the parameter picked last in a panel on the right. A checkbox shows or hides one in the
//! device's generated panel; a word in the Control column draws it as a slider or a knob. Each
//! choice is a `device.setPluginParamShown` or `device.setPluginParamControl` command, saved with
//! the project; a hidden parameter keeps its value and automation.

use std::collections::BTreeMap;

use egui::{Align2, Color32, Id, Key, Pos2, Rect, Sense, Ui, Vec2};
use serde_json::json;
use suhina_device_sdk::ParameterControl;
use suhina_engine::model::TrackId;

use super::project_dialog::{CloseChoice, LINE};
use crate::detail::detail_view::{self, DeviceBox, GraphParameter, PluginBox};
use crate::kit::element::{self as el, BUTTON, LABEL, LIST_ROW, Selected};
use crate::kit::theme::{self, PAD};
use crate::kit::widgets::{self, Action};
use crate::kit::{dialog, motion};

/// The dialog's contents: how wide and how tall.
const WIDTH: f32 = 960.0;
const HEIGHT: f32 = 600.0;
/// The line under the title and the status line above the buttons.
const TOP: f32 = 32.0;
const STATUS: f32 = 22.0;
/// The library sidebar's and the selected parameter's widths, and the narrowest the table is
/// kept when they are both shown: a narrower dialog drops the panel, then the sidebar.
const SIDEBAR: f32 = 170.0;
const DETAIL: f32 = 250.0;
const TABLE_MIN: f32 = 380.0;
/// The shortest body that still leaves the selected parameter's fixed-height panel whole, with
/// its padding; a shorter dialog drops the panel rather than cut its lower controls off.
const DETAIL_MIN: f32 = 330.0;
/// One row of the table and one item of the sidebar.
const ROW: f32 = 22.0;
const ITEM: f32 = 24.0;

/// The manager's colors, every one from the style sheet, as the plug-in manager's are.
#[derive(Debug, Clone, Copy)]
struct Inks {
    primary: Color32,
    secondary: Color32,
    hint: Color32,
    value: Color32,
    accent: Color32,
    ok: Color32,
    inverse: Color32,
    line: Color32,
    strong_line: Color32,
    control: Color32,
    picked: Color32,
    hovered: Color32,
}

impl Inks {
    fn read() -> Self {
        let row = || LIST_ROW.attribute("kind", "plugin");
        Self {
            primary: el::name_ink(),
            secondary: el::caption_ink(),
            hint: el::hint_ink(),
            value: el::value_ink(),
            accent: el::accent_ink(),
            ok: LABEL.attribute("kind", "ok").look().color(),
            inverse: LABEL.attribute("kind", "inverse").look().color(),
            line: el::row_line(),
            strong_line: BUTTON.look().border(),
            control: el::app_fill("control"),
            picked: row().attr(Selected, true).look().background(),
            hovered: row().pointer(true, false, false).look().background(),
        }
    }
}

thread_local! {
    static INKS: std::cell::Cell<Option<Inks>> = const { std::cell::Cell::new(None) };
}

fn ink() -> Inks {
    INKS.with(|cell| {
        cell.get().unwrap_or_else(|| {
            let inks = Inks::read();
            cell.set(Some(inks));
            inks
        })
    })
}

#[derive(Clone, Copy)]
enum Choice {
    Done,
}

impl CloseChoice for Choice {
    fn close() -> Self {
        Self::Done
    }
}

/// Draws the parameter manager of `device` over `area`; its changes go in `actions`. The dialog's
/// target lives in the detail area's memory ([`detail_view::open_configure`]), which closes it
/// when the device is gone.
pub fn show(ui: &Ui, area: Rect, track: TrackId, device: &DeviceBox, actions: &mut Vec<Action>) {
    let Some(plugin) = &device.plugin else { return };
    let title = format!("Configure {}", device.name);
    let style_class = dialog::enter("plugin-configure");
    crate::kit::floating::area(ui.ctx(), Id::unique("plugin-configure-dialog"), crate::kit::floating::Kind::Own)
        .order(egui::Order::Foreground)
        .fixed_pos(area.min)
        .show(ui.ctx(), |ui| {
            let mut styled = style_class.ui(ui);
            let ui = &mut *styled;
            ui.set_min_size(area.size());
            draw(ui, &style_class, area, track, device, plugin, &title, actions);
        });
}

/// The parts of the dialog's content box, each `None` where the dialog is too narrow for it.
struct Parts {
    top: Rect,
    sidebar: Option<Rect>,
    middle: Rect,
    detail: Option<Rect>,
    status: Rect,
}

fn parts(inner: Rect) -> Parts {
    let top = Rect::from_min_size(inner.min, Vec2::new(inner.width(), TOP));
    let status = Rect::from_min_max(
        Pos2::new(inner.left(), inner.bottom() - dialog::BUTTON_HEIGHT - STATUS),
        Pos2::new(inner.right(), inner.bottom() - dialog::BUTTON_HEIGHT),
    );
    let body = Rect::from_min_max(Pos2::new(inner.left(), top.bottom()), Pos2::new(inner.right(), status.top()));
    let detail_fits = body.width() >= SIDEBAR + DETAIL + TABLE_MIN && body.height() >= DETAIL_MIN;
    let sidebar_fits = body.width() >= SIDEBAR + TABLE_MIN;
    let sidebar = sidebar_fits.then(|| Rect::from_min_max(body.min, Pos2::new(body.left() + SIDEBAR, body.bottom())));
    let detail = detail_fits.then(|| Rect::from_min_max(Pos2::new(body.right() - DETAIL, body.top()), body.max));
    let middle = Rect::from_min_max(
        Pos2::new(sidebar.map_or(body.left(), |s| s.right()), body.top()),
        Pos2::new(detail.map_or(body.right(), |d| d.left()), body.bottom()),
    );
    Parts { top, sidebar, middle, detail, status }
}

/// A section heading: small and quiet, as the plug-in manager's are.
fn heading(painter: &egui::Painter, rect: Rect, text: &str) {
    widgets::text_in(
        painter,
        rect,
        Align2::LEFT_CENTER,
        &text.to_uppercase(),
        theme::ui_font(theme::TEXT_TINY),
        ink().hint,
    );
}

/// A clickable line of the sidebar: lit while `on`, with a count on the right. True when clicked.
fn side_item(ui: &Ui, painter: &egui::Painter, rect: Rect, id: &str, text: &str, count: usize, on: bool) -> bool {
    let label = format!("Show {text} ({count})");
    let response = widgets::button_area(ui, rect, Id::unique(("parameter-side", id)), &label);
    let hovered = widgets::hover(ui, &response);
    if on {
        painter.rect_filled(rect, 3.0, ink().picked);
    } else if hovered > 0.0 {
        painter.rect_filled(rect, 3.0, ink().hovered.gamma_multiply(hovered));
    }
    let small = theme::ui_font(theme::TEXT_SMALL);
    let words =
        Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.top()), Pos2::new(rect.right() - 36.0, rect.bottom()));
    widgets::text_in(
        painter,
        words,
        Align2::LEFT_CENTER,
        text,
        small.clone(),
        if on { ink().primary } else { ink().secondary },
    );
    let number =
        Rect::from_min_max(Pos2::new(rect.right() - 44.0, rect.top()), Pos2::new(rect.right() - 8.0, rect.bottom()));
    widgets::text_in(painter, number, Align2::RIGHT_CENTER, &count.to_string(), small, ink().hint);
    response.clicked()
}

/// A tag: a word in a thin frame. Returns its right edge.
fn tag(ui: &Ui, painter: &egui::Painter, at: Pos2, text: &str) -> f32 {
    let small = theme::ui_font(theme::TEXT_SMALL);
    let width = widgets::text_width(ui, text, small.clone()) + 16.0;
    let rect = Rect::from_min_size(at, Vec2::new(width, 20.0));
    let color = if text == "Hidden" { ink().hint } else { ink().secondary };
    painter.rect_stroke(rect, 3.0, theme::hairline(ink().strong_line), egui::StrokeKind::Inside);
    widgets::text_in(painter, rect, Align2::CENTER_CENTER, text, small, color);
    rect.right()
}

/// A switch: the kit's toggle, in the accent when on. Its state is read by the caller; a click
/// asks for the other one.
fn switch(ui: &Ui, painter: &egui::Painter, rect: Rect, id: Id, on: bool, label: &str) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
    let t = motion::toward(ui.ctx(), id.with("on"), on, motion::HOVER);
    let fill = motion::mix(ink().control, ink().accent, t);
    let radius = rect.height() / 2.0;
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(rect, radius, theme::hairline(ink().strong_line), egui::StrokeKind::Inside);
    let x = rect.left() + radius + (rect.width() - 2.0 * radius) * t;
    let knob = motion::mix(ink().secondary, ink().inverse, t);
    painter.circle_filled(Pos2::new(x, rect.center().y), radius - 3.0, knob);
    response
}

/// A link: text in the accent, underlined, with `label` for readers and tests. True when clicked.
fn link(ui: &Ui, painter: &egui::Painter, rect: Rect, id: Id, text: &str, label: &str) -> bool {
    let small = theme::ui_font(theme::TEXT_SMALL);
    let width = widgets::text_width(ui, text, small.clone()).min(rect.width());
    let at = Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - rect.height() / 2.0),
        Vec2::new(width, rect.height()),
    );
    let response = widgets::button_area(ui, at, id, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    let color = motion::mix(ink().accent, ink().primary, widgets::hover(ui, &response));
    widgets::text_in(painter, at, Align2::LEFT_CENTER, text, small, color);
    painter.hline(at.x_range(), at.center().y + 7.0, egui::Stroke::new(1.0, color));
    response.clicked()
}

/// Text wrapped to `width` from `top`; returns its bottom.
fn wrapped(painter: &egui::Painter, left: f32, top: f32, width: f32, text: &str, color: Color32) -> f32 {
    let galley = painter.layout(text.to_string(), theme::ui_font(theme::TEXT_SMALL), color, width.max(10.0));
    let height = galley.size().y;
    widgets::paint_text(painter, Pos2::new(left, top), galley, color);
    top + height
}

/// The parameter's value as its row and detail panel write it.
fn value_text(parameter: &GraphParameter) -> String {
    if matches!(parameter.control, ParameterControl::Choice | ParameterControl::Radio) {
        return parameter.ui.options.get(parameter.value as usize).cloned().unwrap_or_default();
    }
    format!("{} {}", widgets::fixed(parameter.value, parameter.ui.decimals), parameter.unit).trim().to_owned()
}

/// A whole number from a parameter id, for the hidden and knob lists.
fn id_of(parameter: &GraphParameter) -> Option<u32> {
    parameter.id.parse().ok()
}

fn is_hidden(plugin: &PluginBox, parameter: &GraphParameter) -> bool {
    id_of(parameter).is_some_and(|id| plugin.hidden.contains(&id))
}

fn is_knob(parameter: &GraphParameter) -> bool {
    matches!(parameter.control, ParameterControl::Knob | ParameterControl::LogKnob)
}

/// The table's columns: checkbox, name, group, value, control, status.
fn column_spans(rect: Rect) -> Vec<(f32, f32)> {
    let fixed = 30.0 + 96.0 + 76.0 + 78.0 + 88.0;
    let name = (rect.width() - fixed).max(80.0);
    let widths = [30.0, name, 96.0, 76.0, 78.0, 88.0];
    let mut x = rect.left();
    widths
        .iter()
        .map(|width| {
            let left = x;
            x += width;
            (left, x)
        })
        .collect()
}

/// The dialog's box over `area`, the window dimmed behind it, with its title row a drag handle:
/// a drag moves it, and where it was left stays for the device while the dialog is open. A
/// click on Close sets `closed`. Returns the content box under the title row.
#[allow(clippy::too_many_arguments)]
fn movable_panel(
    ui: &Ui,
    dialog: &el::Entered,
    area: Rect,
    content: Vec2,
    title: &str,
    drag_id: Id,
    offset_id: Id,
    closed: &mut Option<Choice>,
) -> Rect {
    let behind = ui.interact(area, Id::unique(("dialog-behind", title)), Sense::click_and_drag());
    let _swallowed = behind.clicked();
    let painter = ui.painter_at(area);
    painter.rect_filled(
        area,
        0.0,
        crate::kit::style_class::opaque_surface_or(el::app_fill("window")).gamma_multiply(0.6),
    );
    let size = dialog::size(dialog, area, content, true);
    let mut offset = ui.data(|d| d.get_temp::<Vec2>(offset_id)).unwrap_or_default();
    let limit = Vec2::new(((area.width() - size.x) / 2.0).max(0.0), ((area.height() - size.y) / 2.0).max(0.0));
    offset = Vec2::new(offset.x.clamp(-limit.x, limit.x), offset.y.clamp(-limit.y, limit.y));
    let outer = Rect::from_center_size(area.center() + offset, size);
    let (painted, title_row) = dialog::paint(&painter, dialog, outer, Some(title));
    // The title row drags the box; its Close button keeps the room at its right.
    let grip = Rect::from_min_max(
        painted.title.min,
        Pos2::new((painted.title.right() - 60.0).max(painted.title.left()), painted.title.bottom()),
    );
    let drag = ui.interact(grip, drag_id, Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
    drag.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Move the parameter manager"));
    if drag.dragged() {
        offset += drag.drag_delta();
        offset = Vec2::new(offset.x.clamp(-limit.x, limit.x), offset.y.clamp(-limit.y, limit.y));
        ui.data_mut(|d| d.insert_temp(offset_id, offset));
    }
    let response = dialog::close_button(ui, &painter, painted.title, Id::unique(("dialog-close", title)), title);
    drop(title_row);
    if response.clicked() {
        *closed = Some(Choice::close());
    }
    painted.content
}

#[allow(clippy::too_many_arguments)]
fn draw(
    ui: &mut Ui,
    dialog: &el::Entered,
    area: Rect,
    track: TrackId,
    device: &DeviceBox,
    plugin: &PluginBox,
    title: &str,
    actions: &mut Vec<Action>,
) {
    let mut closed: Option<Choice> = None;
    let content = movable_panel(
        ui,
        dialog,
        area,
        Vec2::new(WIDTH, HEIGHT),
        title,
        Id::unique(("plugin-configure-drag", track.0, device.at.value())),
        detail_view::configure_offset_id(track, &device.at),
        &mut closed,
    );
    let painter = ui.painter_at(area);
    INKS.with(|cell| cell.set(Some(Inks::read())));
    let parts = parts(content);
    let line = theme::hairline(ink().line);
    painter.hline(parts.top.x_range(), parts.top.bottom() - 0.5, line);
    painter.hline(parts.status.x_range(), parts.status.top() + 0.5, line);
    if let Some(sidebar) = parts.sidebar {
        painter.vline(sidebar.right() - 0.5, sidebar.y_range(), line);
    }
    if let Some(detail) = parts.detail {
        painter.vline(detail.left() + 0.5, detail.y_range(), line);
    }

    let filter_id = detail_view::configure_filter_id(track, &device.at);
    let shelf_id = detail_view::configure_shelf_id(track, &device.at);
    let selected_id = detail_view::configure_selected_id(track, &device.at);
    let mut filter = ui.data(|d| d.get_temp::<String>(filter_id)).unwrap_or_default();
    let mut shelf = ui.data(|d| d.get_temp::<String>(shelf_id)).unwrap_or_else(|| "all".into());
    let mut selected = ui.data(|d| d.get_temp::<String>(selected_id)).unwrap_or_default();
    let total = plugin.parameters.len();
    let hidden = plugin.parameters.iter().filter(|p| is_hidden(plugin, p)).count();
    let shown = total.saturating_sub(hidden);

    draw_top(&painter, parts.top, device, total, shown, hidden);

    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    for parameter in &plugin.parameters {
        let group = if parameter.ui.group.is_empty() { "Ungrouped".to_string() } else { parameter.ui.group.clone() };
        *groups.entry(group).or_default() += 1;
    }
    if let Some(rect) = parts.sidebar {
        let rect = rect.shrink2(Vec2::new(PAD * 1.5, PAD));
        let mut y = rect.top();
        heading(&painter, Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 18.0)), "Library");
        y += 20.0;
        for (id, text, count) in [("all", "All", total), ("shown", "Shown", shown), ("hidden", "Hidden", hidden)] {
            let row = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), ITEM));
            if side_item(ui, &painter, row, id, text, count, shelf == id) {
                shelf = id.into();
                ui.data_mut(|d| d.insert_temp(shelf_id, shelf.clone()));
            }
            y = row.bottom();
        }
        y += PAD;
        heading(&painter, Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 18.0)), "Groups");
        y += 20.0;
        let reset = Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() - 20.0), Vec2::new(rect.width(), 20.0));
        let list = Rect::from_min_max(Pos2::new(rect.left(), y), Pos2::new(rect.right(), reset.top() - PAD));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().id_salt("parameter-groups").auto_shrink([false, false]).show(ui, |ui| {
                for (group, count) in &groups {
                    let (row, _) = ui.allocate_exact_size(Vec2::new(list.width(), ITEM), Sense::hover());
                    let id = format!("group:{group}");
                    if side_item(ui, ui.painter(), row, &id, group, *count, shelf == id) {
                        shelf = id.clone();
                        ui.data_mut(|d| d.insert_temp(shelf_id, shelf.clone()));
                    }
                }
            });
        });
        if link(ui, &painter, reset, Id::unique("parameter-reset"), "Reset filters", "Reset the parameter filters") {
            filter.clear();
            shelf = "all".into();
            ui.data_mut(|d| {
                d.remove::<String>(filter_id);
                d.remove::<String>(shelf_id);
            });
        }
    }

    let needle = filter.trim().to_lowercase();
    let matching: Vec<&GraphParameter> = plugin
        .parameters
        .iter()
        .filter(|p| {
            let group = if p.ui.group.is_empty() { "Ungrouped" } else { p.ui.group.as_str() };
            let shelf_fits = match shelf.as_str() {
                "" | "all" => true,
                "shown" => !is_hidden(plugin, p),
                "hidden" => is_hidden(plugin, p),
                other => other.strip_prefix("group:").is_some_and(|name| name == group),
            };
            shelf_fits
                && (needle.is_empty()
                    || p.name.to_lowercase().contains(&needle)
                    || group.to_lowercase().contains(&needle))
        })
        .collect();
    if selected.is_empty()
        && let Some(first) = matching.first()
    {
        selected = first.id.clone();
    }

    let middle = parts.middle.shrink2(Vec2::new(PAD * 1.5, PAD));
    let search = Rect::from_min_size(middle.min, Vec2::new(middle.width(), 24.0));
    let edit = widgets::text_input_at(
        ui,
        search,
        egui::TextEdit::singleline(&mut filter)
            .hint_text("Search by name or group")
            .font(theme::ui_font(theme::TEXT_SMALL)),
    );
    edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search parameters"));
    if edit.changed() {
        ui.data_mut(|d| d.insert_temp(filter_id, filter.clone()));
    }
    let table = Rect::from_min_max(Pos2::new(middle.left(), search.bottom() + PAD), middle.max);
    let header = Rect::from_min_size(table.min, Vec2::new(table.width(), ROW + 4.0));
    let all_shown = !matching.is_empty() && matching.iter().all(|p| !is_hidden(plugin, p));
    let mut bulk = draw_header(ui, &painter, header, all_shown, !matching.is_empty());
    let below = Rect::from_min_max(Pos2::new(table.left(), header.bottom() + 1.0), table.max);
    let mut toggled: Option<(String, bool)> = None;
    let mut control_changed: Option<(String, bool)> = None;
    let mut picked: Option<String> = None;
    if matching.is_empty() {
        widgets::text_in(
            &painter,
            Rect::from_min_size(below.min, Vec2::new(below.width(), LINE)),
            Align2::LEFT_CENTER,
            "No parameter matches",
            theme::ui_font(theme::TEXT_SMALL),
            ink().hint,
        );
    } else {
        let spans = column_spans(below);
        ui.scope_builder(egui::UiBuilder::new().max_rect(below), |ui| {
            egui::ScrollArea::vertical().id_salt("parameter-rows").auto_shrink([false, false]).show_rows(
                ui,
                ROW,
                matching.len(),
                |ui, range| {
                    for index in range {
                        let Some(parameter) = matching.get(index) else { continue };
                        let (rect, response) = ui.allocate_exact_size(Vec2::new(below.width(), ROW), Sense::click());
                        let painter = ui.painter_at(rect);
                        let lit = parameter.id == selected;
                        if lit {
                            painter.rect_filled(rect, 0.0, ink().picked);
                            painter.rect_filled(
                                Rect::from_min_size(rect.min, Vec2::new(2.0, rect.height())),
                                0.0,
                                ink().accent,
                            );
                        } else if ui.rect_contains_pointer(rect) {
                            painter.rect_filled(rect, 0.0, ink().hovered);
                        }
                        painter.hline(
                            rect.x_range(),
                            rect.bottom() - 0.5,
                            theme::hairline(ink().line.gamma_multiply(0.5)),
                        );
                        let shown = !is_hidden(plugin, parameter);
                        // The checkbox in the first column.
                        let check = Rect::from_center_size(
                            Pos2::new((spans[0].0 + spans[0].1) / 2.0, rect.center().y),
                            Vec2::splat(16.0),
                        );
                        let label = format!("Show {} on {}", parameter.name, device.name);
                        let check_id = Id::unique(("parameter-show", track.0, device.at.value(), index, &parameter.id));
                        let check_response =
                            widgets::check_box_named(ui, &painter, check, check_id, ("", &label), shown);
                        if check_response.clicked() {
                            toggled = Some((parameter.id.clone(), shown));
                        }
                        let small = theme::ui_font(theme::TEXT_SMALL);
                        let cell = |index: usize| {
                            Rect::from_min_max(
                                Pos2::new(spans[index].0 + 4.0, rect.top()),
                                Pos2::new(spans[index].1 - 4.0, rect.bottom()),
                            )
                        };
                        let name = Rect::from_min_max(cell(1).min, cell(1).max);
                        crate::kit::table::cell(
                            ui,
                            &painter,
                            name,
                            Id::unique(("parameter-name", track.0, index, &parameter.id)),
                            &parameter.name,
                            small.clone(),
                            if shown { ink().primary } else { ink().hint },
                            None,
                        );
                        crate::kit::table::cell(
                            ui,
                            &painter,
                            cell(2),
                            Id::unique(("parameter-group", track.0, index, &parameter.id)),
                            &parameter.ui.group,
                            small.clone(),
                            ink().secondary,
                            None,
                        );
                        crate::kit::table::cell(
                            ui,
                            &painter,
                            cell(3),
                            Id::unique(("parameter-value", track.0, index, &parameter.id)),
                            &value_text(parameter),
                            small.clone(),
                            ink().value,
                            None,
                        );
                        let control = cell(4);
                        if parameter.control == ParameterControl::Toggle {
                            crate::kit::table::cell(
                                ui,
                                &painter,
                                control,
                                Id::unique(("parameter-control", track.0, index, &parameter.id)),
                                "Toggle",
                                small.clone(),
                                ink().hint,
                                None,
                            );
                        } else {
                            let word = if is_knob(parameter) { "Knob" } else { "Slider" };
                            let next = if is_knob(parameter) { "slider" } else { "knob" };
                            let label = format!("Draw {} as a {next}", parameter.name);
                            let response = widgets::button_area(
                                ui,
                                control,
                                Id::unique(("parameter-control", track.0, device.at.value(), index, &parameter.id)),
                                &label,
                            )
                            .on_hover_text(&label);
                            let color = if response.hovered() { ink().accent } else { ink().secondary };
                            widgets::text_in(&painter, control, Align2::LEFT_CENTER, word, small.clone(), color);
                            if response.clicked() {
                                control_changed = Some((parameter.id.clone(), !is_knob(parameter)));
                            }
                        }
                        let status = cell(5);
                        let color = if shown { ink().ok } else { ink().hint };
                        painter.circle_filled(Pos2::new(status.left() + 4.0, rect.center().y), 3.5, color);
                        widgets::text_in(
                            &painter,
                            Rect::from_min_max(Pos2::new(status.left() + 13.0, rect.top()), status.max),
                            Align2::LEFT_CENTER,
                            if shown { "Shown" } else { "Hidden" },
                            small,
                            color,
                        );
                        if response.clicked() {
                            picked = Some(parameter.id.clone());
                        }
                    }
                },
            );
        });
    }
    if let Some(id) = picked {
        selected = id.clone();
        ui.data_mut(|d| d.insert_temp(selected_id, id));
    }
    if let Some((param, knob)) = control_changed {
        actions.push(Action::new(
            "device.setPluginParamControl",
            json!({
                "track": track.0,
                "device": device.at.value(),
                "param": param,
                "control": if knob { "knob" } else { "slider" },
            }),
        ));
    }
    if let Some(want) = bulk.take() {
        let params: Vec<&str> = matching.iter().map(|p| p.id.as_str()).collect();
        actions.push(Action::new(
            "device.setPluginParamsShown",
            json!({ "track": track.0, "device": device.at.value(), "params": params, "shown": want }),
        ));
    }

    if let Some(rect) = parts.detail {
        draw_detail(ui, &painter, rect.shrink2(Vec2::new(PAD * 2.0, PAD)), device, plugin, &selected, &mut toggled);
    }
    if let Some((param, shown)) = toggled {
        actions.push(Action::new(
            "device.setPluginParamShown",
            json!({ "track": track.0, "device": device.at.value(), "param": param, "shown": !shown }),
        ));
    }

    draw_status(&painter, parts.status, total, shown, hidden);
    let done_label = format!("Close the parameters of {}", device.name);
    let buttons = {
        let mut buttons = Vec::new();
        if hidden > 0 {
            buttons.push(dialog::Action::new("Show all", "Show every parameter again"));
        }
        buttons.push(dialog::Action::new("Done", &done_label));
        buttons
    };
    let clicked = dialog::actions(ui, &painter, content, &buttons);
    let show_all = clicked.is_some_and(|index| hidden > 0 && index == 0);
    let done = clicked.is_some_and(|index| index == buttons.len() - 1)
        || closed.is_some()
        || ui.input(|i| i.key_pressed(Key::Escape));
    if show_all {
        actions
            .push(Action::new("device.showAllPluginParams", json!({ "track": track.0, "device": device.at.value() })));
    }
    if done {
        detail_view::close_configure(ui.ctx());
    }
}

fn draw_top(painter: &egui::Painter, rect: Rect, device: &DeviceBox, total: usize, shown: usize, hidden: usize) {
    let rect = rect.shrink2(Vec2::new(PAD * 2.0, 0.0));
    let small = theme::ui_font(theme::TEXT_SMALL);
    let left = format!("{} · {total} parameters · {shown} shown", device.kind);
    widgets::text_in(painter, rect, Align2::LEFT_CENTER, &left, small.clone(), ink().secondary);
    let right = format!("{hidden} hidden");
    widgets::text_in(painter, rect, Align2::RIGHT_CENTER, &right, small, ink().hint);
}

fn draw_header(ui: &Ui, painter: &egui::Painter, rect: Rect, all_shown: bool, any: bool) -> Option<bool> {
    let spans = column_spans(rect);
    let clipped = painter.with_clip_rect(rect);
    let small = theme::ui_font(theme::TEXT_TINY);
    let mut bulk = None;
    if any {
        let check =
            Rect::from_center_size(Pos2::new((spans[0].0 + spans[0].1) / 2.0, rect.center().y), Vec2::splat(16.0));
        let label = if all_shown { "Hide every filtered parameter" } else { "Show every filtered parameter" };
        let response =
            widgets::check_box_named(ui, &clipped, check, Id::unique("parameter-bulk"), ("", label), all_shown);
        if response.clicked() {
            bulk = Some(!all_shown);
        }
    }
    for (index, text) in ["On", "Name", "Group", "Value", "Control", "Status"].iter().enumerate() {
        if index == 0 {
            continue;
        }
        let cell = Rect::from_min_max(
            Pos2::new(spans[index].0 + 4.0, rect.top()),
            Pos2::new(spans[index].1 - 4.0, rect.bottom()),
        );
        widgets::text_in(&clipped, cell, Align2::LEFT_CENTER, text, small.clone(), ink().hint);
    }
    clipped.hline(rect.x_range(), rect.bottom() - 1.0, theme::hairline(ink().line));
    bulk
}

fn draw_status(painter: &egui::Painter, rect: Rect, total: usize, shown: usize, hidden: usize) {
    let rect = rect.shrink2(Vec2::new(PAD * 2.0, 0.0));
    let small = theme::ui_font(theme::TEXT_SMALL);
    let left = format!("{total} parameters · {shown} shown · {hidden} hidden");
    widgets::text_in(painter, rect, Align2::LEFT_CENTER, &left, small.clone(), ink().secondary);
    let note = "Changes save with the project";
    widgets::text_in(painter, rect, Align2::RIGHT_CENTER, note, small.clone(), ink().secondary);
    let width = painter.layout_no_wrap(note.to_string(), small, ink().secondary).size().x;
    painter.circle_filled(Pos2::new(rect.right() - width - 10.0, rect.center().y), 3.5, ink().ok);
}

#[allow(clippy::too_many_arguments)]
fn draw_detail(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    device: &DeviceBox,
    plugin: &PluginBox,
    selected: &str,
    toggled: &mut Option<(String, bool)>,
) {
    let parameter = plugin.parameters.iter().find(|p| p.id == selected).or_else(|| plugin.parameters.first());
    let Some(parameter) = parameter else {
        widgets::text_in(
            painter,
            Rect::from_min_size(rect.min, Vec2::new(rect.width(), LINE)),
            Align2::LEFT_CENTER,
            "Pick a parameter to see it here",
            theme::ui_font(theme::TEXT_SMALL),
            ink().hint,
        );
        return;
    };
    let small = theme::ui_font(theme::TEXT_SMALL);
    let mut y = rect.top();
    heading(
        painter,
        Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 18.0)),
        "Selected parameter",
    );
    y += 20.0;
    let name_font = theme::ui_font(theme::TEXT + 5.0);
    widgets::text_in(
        painter,
        Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 28.0)),
        Align2::LEFT_CENTER,
        &parameter.name,
        name_font,
        ink().primary,
    );
    y += 28.0;
    let group = if parameter.ui.group.is_empty() { "No group".to_string() } else { parameter.ui.group.clone() };
    widgets::text_in(
        painter,
        Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 20.0)),
        Align2::LEFT_CENTER,
        &group,
        small.clone(),
        ink().secondary,
    );
    y += 26.0;
    let mut x = rect.left();
    let state = if is_hidden(plugin, parameter) { "Hidden" } else { "Shown" };
    for text in [device.kind.as_str(), state] {
        x = tag(ui, painter, Pos2::new(x, y), text) + 6.0;
    }
    y += 32.0;
    painter.hline(rect.x_range(), y, theme::hairline(ink().line));
    y += 12.0;
    let shown = !is_hidden(plugin, parameter);
    let toggle = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(36.0, 20.0));
    let label = format!("Shown in panel: {}", parameter.name);
    let response = switch(ui, painter, toggle, Id::unique(("parameter-shown", &parameter.id)), shown, &label);
    if response.clicked() {
        *toggled = Some((parameter.id.clone(), shown));
    }
    widgets::text_in(
        painter,
        Rect::from_min_max(Pos2::new(toggle.right() + 10.0, toggle.top()), Pos2::new(rect.right(), toggle.bottom())),
        Align2::LEFT_CENTER,
        "Shown in panel",
        small.clone(),
        ink().primary,
    );
    y = toggle.bottom() + 12.0;
    painter.hline(rect.x_range(), y, theme::hairline(ink().line));
    y += 10.0;
    let value_left = rect.left() + 92.0;
    let mut pair = |name: &str, value: &str| {
        let at = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 22.0));
        widgets::text_in(painter, at, Align2::LEFT_CENTER, name, small.clone(), ink().secondary);
        widgets::text_in(
            painter,
            Rect::from_min_max(Pos2::new(value_left, at.top()), at.max),
            Align2::LEFT_CENTER,
            value,
            small.clone(),
            ink().primary,
        );
        y = at.bottom();
    };
    pair("ID", &parameter.id);
    pair(
        "Range",
        &format!(
            "{} – {}",
            widgets::fixed(parameter.min, parameter.ui.decimals),
            widgets::fixed(parameter.max, parameter.ui.decimals)
        ),
    );
    pair("Default", &widgets::fixed(parameter.default, parameter.ui.decimals));
    pair("Value", &value_text(parameter));
    pair(
        "Control",
        if parameter.control == ParameterControl::Toggle {
            "Toggle"
        } else if is_knob(parameter) {
            "Knob"
        } else {
            "Slider"
        },
    );
    y += 6.0;
    let button = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 24.0));
    let label = if shown {
        format!("Hide {} from the panel", parameter.name)
    } else {
        format!("Show {} in the panel", parameter.name)
    };
    if widgets::button_with_id(
        ui,
        painter,
        button,
        Id::unique(("parameter-toggle", &parameter.id)),
        if shown { "Hide from panel" } else { "Show in panel" },
        &label,
        false,
    )
    .clicked()
    {
        *toggled = Some((parameter.id.clone(), shown));
    }
    y = button.bottom() + PAD;
    let note = "Hidden parameters keep their value and automation.";
    wrapped(painter, rect.left(), y, rect.width(), note, ink().hint);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use suhina_engine::model::{Device, DeviceKind};
    use suhina_session::{PluginReport, PluginStatus};

    use crate::detail::detail_view::{Detail, build_with};

    fn param(id: u32, name: &str) -> suhina_plugins::ParamInfo {
        suhina_plugins::ParamInfo {
            id,
            name: name.into(),
            group: String::new(),
            min: 0.0,
            max: 1.0,
            default: 0.0,
            value: 0.0,
            text: String::new(),
            steps: 0,
            list: false,
            automatable: true,
            read_only: false,
            hidden: false,
        }
    }

    /// A running plug-in on the demo project's first track, with a Mix and a Drive parameter.
    fn device(hidden: Vec<u32>) -> (TrackId, DeviceBox) {
        let mut project = crate::demo::demo_project();
        let mut verb = Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() });
        verb.hidden_params = hidden;
        let track = project.tracks[0].id;
        let channel = project.tracks[0].channel.expect("the demo track has a channel");
        project.channels.iter_mut().find(|c| c.id == channel).expect("the track's channel").devices.push(verb);
        let report = PluginReport {
            status: PluginStatus::Running,
            plugin: Some(("Verb".into(), "Vendor".into(), "same")),
            instrument: false,
            latency: 0,
            editor_open: false,
            editor_embedded: None,
            blocks: 0,
            late_blocks: 0,
            longest_us: 0,
            no_time: 0,
            longest_process_us: 0,
            average_process_us: 0,
            state_refused: None,
            ara: false,
            params: Some(vec![param(1, "Mix"), param(2, "Drive")].into()),
        };
        let Detail::Devices(chain) = build_with(
            &project,
            Some(track),
            None,
            &mut |_, _| Some(report.clone()),
            crate::detail::device_widgets::Lists::default(),
        ) else {
            panic!()
        };
        let device = chain.devices.iter().find(|d| d.name == "Verb").expect("the plug-in").clone();
        (track, device)
    }

    #[test]
    fn the_title_bar_drags_the_parameter_manager() {
        let (track, device) = device(Vec::new());
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1100.0, 760.0)).build_ui_state(
                |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
                Vec::new(),
            );
        harness.run();
        let from = harness.get_by_label("Move the parameter manager").rect().center();
        let to = from + Vec2::new(60.0, 30.0);
        harness.hover_at(from);
        harness.step();
        harness.drag_at(from);
        harness.step();
        harness.hover_at(to);
        harness.step();
        harness.drop_at(to);
        harness.run();
        let offset = harness
            .ctx
            .data(|d| d.get_temp::<Vec2>(detail_view::configure_offset_id(track, &device.at)))
            .expect("the dialog moved");
        assert!(offset.x > 0.0 && offset.y > 0.0, "{offset:?}");
    }

    #[test]
    fn a_row_check_box_works_without_the_detail_panel() {
        let (track, device) = device(Vec::new());
        let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(700.0, 500.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
            Vec::new(),
        );
        harness.run();
        harness.get_by_label("Show Mix on Verb").click();
        harness.run();
        let action = harness.state().iter().find(|a| a.id == "device.setPluginParamShown");
        assert_eq!(
            action.map(|a| a.params.clone()),
            Some(json!({ "track": track.0, "device": 0, "param": "1", "shown": false }))
        );
    }

    #[test]
    fn a_short_dialog_drops_the_detail_panel() {
        let (track, device) = device(Vec::new());
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1100.0, 400.0)).build_ui_state(
                |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
                Vec::new(),
            );
        harness.run();
        assert!(harness.query_by_label("Show Mix on Verb").is_some(), "the table still lists the parameters");
        assert!(
            harness.query_by_label("Shown in panel: Mix").is_none(),
            "the detail panel, whose lower controls would be cut off, is dropped"
        );
    }

    #[test]
    fn a_parameter_is_hidden_from_its_check_box() {
        let (track, device) = device(Vec::new());
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1100.0, 760.0)).build_ui_state(
                |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
                Vec::new(),
            );
        harness.run();
        harness.get_by_label("Show Mix on Verb").click();
        harness.run();
        let actions = harness.state();
        assert_eq!(actions.len(), 1, "{actions:?}");
        assert_eq!(actions[0].id, "device.setPluginParamShown");
        assert_eq!(actions[0].params, json!({ "track": track.0, "device": 0, "param": "1", "shown": false }));
    }

    #[test]
    fn a_hidden_parameter_can_be_shown_and_all_of_them_again() {
        let (track, device) = device(vec![1]);
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1100.0, 760.0)).build_ui_state(
                |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
                Vec::new(),
            );
        harness.run();
        harness.get_by_label("Show Mix on Verb").click();
        harness.run();
        assert_eq!(harness.state()[0].params, json!({ "track": track.0, "device": 0, "param": "1", "shown": true }));
        harness.get_by_label("Show every parameter again").click();
        harness.run();
        let show_all = harness.state().iter().find(|a| a.id == "device.showAllPluginParams");
        assert_eq!(show_all.map(|a| a.params.clone()), Some(json!({ "track": track.0, "device": 0 })));
    }

    #[test]
    fn the_header_check_box_hides_every_filtered_parameter() {
        let (track, device) = device(Vec::new());
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1100.0, 760.0)).build_ui_state(
                |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
                Vec::new(),
            );
        harness.run();
        harness.get_by_label("Hide every filtered parameter").click();
        harness.run();
        let action = harness.state().iter().find(|a| a.id == "device.setPluginParamsShown");
        assert_eq!(
            action.map(|a| a.params.clone()),
            Some(json!({ "track": track.0, "device": 0, "params": ["1", "2"], "shown": false }))
        );
    }

    #[test]
    fn bulk_selection_honors_the_filter() {
        let (track, device) = device(Vec::new());
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1100.0, 760.0)).build_ui_state(
                |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
                Vec::new(),
            );
        harness.run();
        harness.get_by_label("Search parameters").click();
        harness.get_by_label("Search parameters").type_text("Mix");
        harness.run();
        assert!(harness.query_by_label("Show Drive on Verb").is_none(), "only Mix is filtered in");
        harness.get_by_label("Hide every filtered parameter").click();
        harness.run();
        let action = harness.state().iter().find(|a| a.id == "device.setPluginParamsShown");
        assert_eq!(
            action.map(|a| a.params.clone()),
            Some(json!({ "track": track.0, "device": 0, "params": ["1"], "shown": false }))
        );
    }

    #[test]
    fn a_control_word_draws_a_parameter_as_a_knob() {
        let (track, device) = device(Vec::new());
        let mut harness =
            Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1100.0, 760.0)).build_ui_state(
                |ui, actions: &mut Vec<Action>| show(ui, ui.max_rect(), track, &device, actions),
                Vec::new(),
            );
        harness.run();
        harness.get_by_label("Draw Mix as a knob").click();
        harness.run();
        let action = harness.state().iter().find(|a| a.id == "device.setPluginParamControl");
        assert_eq!(
            action.map(|a| a.params.clone()),
            Some(json!({ "track": track.0, "device": 0, "param": "1", "control": "knob" }))
        );
    }
}
