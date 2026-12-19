// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The device parameter-mapping mode: a per-device panel state that numbers every map-able
//! control with its controller dial position, lets the user pick one, enable or disable it,
//! change its order directly by typing, and choose or save named configurations. The persisted
//! map lives in the device's `suhina/parameter_map` extension; edits run as device commands.

use egui::{Align2, Id, Pos2, Rect, Role, Stroke, Ui, Vec2, WidgetInfo};
use serde_json::json;
use suhina_engine::model::TrackId;

use crate::detail::detail_view::{DeviceAt, DeviceBox, hint_ink, title_ink};
use crate::kit::element::{BUTTON, Look, MAPPING_OVERLAY};
use crate::kit::menu;
use crate::kit::theme::{self, PAD};
use crate::kit::widgets::{self, Action};

/// What the window remembers between frames: which device's mapping mode is on, and the
/// parameter picked in it.
#[derive(Clone, Default)]
struct State {
    active: Option<(TrackId, DeviceAt)>,
    selected: Option<String>,
}

fn state_id() -> Id {
    Id::unique("device-parameter-mapping")
}

fn state(ctx: &egui::Context) -> State {
    ctx.data(|data| data.get_temp::<State>(state_id()).unwrap_or_default())
}

fn set_state(ctx: &egui::Context, state: State) {
    ctx.data_mut(|data| data.insert_temp(state_id(), state));
}

fn same_device(active: &Option<(TrackId, DeviceAt)>, track: TrackId, at: &DeviceAt) -> bool {
    active.as_ref().is_some_and(|(active_track, active_at)| *active_track == track && active_at == at)
}

fn order_field_id(track: TrackId, at: &DeviceAt) -> Id {
    Id::unique(("device-map-order", track.0, at))
}

fn config_name_id(track: TrackId, at: &DeviceAt) -> Id {
    Id::unique(("device-map-config-name", track.0, at))
}

fn reset_typing(ctx: &egui::Context, track: TrackId, at: &DeviceAt) {
    let id = order_field_id(track, at);
    ctx.data_mut(|data| {
        data.remove::<String>(id.with("draft"));
        data.insert_temp(id.with("focus"), false);
        data.remove::<String>(config_name_id(track, at));
    });
}

/// Whether parameter mapping is on for the device at `track`/`at`.
pub fn is_active(ctx: &egui::Context, track: TrackId, at: &DeviceAt) -> bool {
    same_device(&state(ctx).active, track, at)
}

/// The parameter picked in the mapping mode, when it is on for this device.
pub fn selected(ctx: &egui::Context, track: TrackId, at: &DeviceAt) -> Option<String> {
    let state = state(ctx);
    same_device(&state.active, track, at).then_some(state.selected).flatten()
}

/// Turns mapping mode on for this device, or off when it was already on.
pub fn toggle(ctx: &egui::Context, track: TrackId, at: &DeviceAt) {
    let mut state = state(ctx);
    if same_device(&state.active, track, at) {
        state.active = None;
        state.selected = None;
    } else {
        state.active = Some((track, at.clone()));
        state.selected = None;
    }
    set_state(ctx, state);
    reset_typing(ctx, track, at);
    ctx.request_repaint();
}

/// Turns mapping mode on for this device without closing it when it was already on.
pub fn activate(ctx: &egui::Context, track: TrackId, at: &DeviceAt) {
    let mut state = state(ctx);
    if !same_device(&state.active, track, at) {
        state.active = Some((track, at.clone()));
        state.selected = None;
        set_state(ctx, state);
        reset_typing(ctx, track, at);
    }
    ctx.request_repaint();
}

/// Leaves mapping mode when it is on for this device.
pub fn exit(ctx: &egui::Context, track: TrackId, at: &DeviceAt) {
    let mut state = state(ctx);
    if same_device(&state.active, track, at) {
        state.active = None;
        state.selected = None;
        set_state(ctx, state);
        reset_typing(ctx, track, at);
    }
}

/// Picks a parameter in the active mapping mode and focuses the order field so the next typed
/// number moves it straight to that controller position.
pub fn select(ctx: &egui::Context, track: TrackId, at: &DeviceAt, parameter: &str) {
    let mut state = state(ctx);
    if !same_device(&state.active, track, at) {
        return;
    }
    state.selected = Some(parameter.to_owned());
    set_state(ctx, state);
    let id = order_field_id(track, at);
    ctx.data_mut(|data| {
        data.remove::<String>(id.with("draft"));
        data.insert_temp(id.with("focus"), true);
    });
    ctx.request_repaint();
}

fn set_map(actions: &mut Vec<Action>, track: TrackId, device: &DeviceBox, mapped: Vec<String>) {
    actions.push(Action::new(
        "device.setParameterMap",
        json!({
            "track": track.0,
            "device": device.at.value(),
            "parameters": mapped,
        }),
    ));
}

fn param_name(device: &DeviceBox, id: &str) -> String {
    device
        .graph
        .as_ref()
        .and_then(|graph| graph.parameters.iter().find(|parameter| parameter.id == id))
        .map(|parameter| parameter.name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| id.to_owned())
}

#[allow(clippy::too_many_arguments)]
fn map_button_face(
    ui: &Ui,
    painter: &egui::Painter,
    right: f32,
    center_y: f32,
    text: &str,
    label: &str,
    id: Id,
    active: bool,
    on_click: impl FnOnce(),
) -> Rect {
    let font = theme::ui_font(theme::TEXT_TINY);
    let width = (widgets::text_width(ui, text, font.clone()) + 14.0).max(32.0);
    let rect = Rect::from_center_size(Pos2::new(right - width / 2.0, center_y), Vec2::new(width, 16.0));
    let response = widgets::button_area(ui, rect, id, label);
    if response.clicked() {
        on_click();
    }
    let el = BUTTON.attribute("kind", "map").response(&response).attr(crate::kit::element::Checked, active).enter();
    let color = el.hover_fade(widgets::hover(ui, &response), Look::color);
    drop(el);
    widgets::text_in(painter, rect, Align2::CENTER_CENTER, text, font, color);
    rect
}

/// A closed device's Parameter Map button: opens the fully expanded panel with mapping mode on,
/// where the controls can be numbered and reordered.
pub fn launch_button(
    ui: &Ui,
    painter: &egui::Painter,
    right: f32,
    center_y: f32,
    track: TrackId,
    device: &DeviceBox,
) -> Rect {
    let label = format!("Map parameters for {}", device.name);
    let id = ui.scope_id().with(("device-map-launch", track.0, &device.at));
    map_button_face(ui, painter, right, center_y, "Parameter Map", &label, id, false, || {
        crate::detail::detail_view::open_expanded(ui.ctx(), track, device.at.clone());
        activate(ui.ctx(), track, &device.at);
    })
}

/// The expanded panel's Parameter Map / Done button, placed with its right edge at `right`,
/// centered on `center_y`; returns the rectangle it took.
pub fn map_button(
    ui: &Ui,
    painter: &egui::Painter,
    right: f32,
    center_y: f32,
    track: TrackId,
    device: &DeviceBox,
) -> Rect {
    let active = is_active(ui.ctx(), track, &device.at);
    let text = if active { "Done" } else { "Parameter Map" };
    let label = if active {
        format!("Finish parameter mapping for {}", device.name)
    } else {
        format!("Map parameters for {}", device.name)
    };
    let id = ui.scope_id().with(("device-map-button", track.0, &device.at));
    map_button_face(ui, painter, right, center_y, text, &label, id, active, || {
        toggle(ui.ctx(), track, &device.at);
    })
}

/// The enabled dial order after typing `order` for `selected`: moving an already mapped parameter
/// or enabling a disabled one (whose highest valid position is after the whole current map).
fn reordered_map(mapped: &[String], selected: &str, order: usize, position: Option<usize>) -> Option<Vec<String>> {
    let max_order = mapped.len() + usize::from(position.is_none());
    let order = order.clamp(1, max_order.max(1));
    match position {
        Some(old_position) => {
            let target = order - 1;
            if target == old_position {
                None
            } else {
                let mut next = mapped.to_vec();
                next.remove(old_position);
                next.insert(target.min(next.len()), selected.to_owned());
                Some(next)
            }
        }
        None => {
            let mut next = mapped.to_vec();
            next.insert((order - 1).min(next.len()), selected.to_owned());
            Some(next)
        }
    }
}

/// Draws the saved-configuration dropdown, name field and Save button right-to-left from `right`;
/// returns the leftmost x they took.
#[allow(clippy::too_many_arguments)]
fn config_controls(
    ui: &mut Ui,
    painter: &egui::Painter,
    header: Rect,
    right: f32,
    scope: &str,
    track: TrackId,
    device: &DeviceBox,
    actions: &mut Vec<Action>,
) -> f32 {
    let mut x = right;
    let cy = header.center().y;
    let custom = device.map_active.is_none() && device.mapped_dials != device.map_candidates;
    let current_config =
        device.map_active.clone().unwrap_or_else(|| if custom { "Custom".into() } else { "Default".into() });
    let dropdown = Rect::from_min_size(Pos2::new(x - 132.0, cy - 9.0), Vec2::new(132.0, 18.0));
    x = dropdown.left() - PAD;
    let dropdown_response = widgets::button_area(
        ui,
        dropdown,
        Id::unique((scope, "device-map-config", track.0, &device.at)),
        format!("Mapping configuration: {current_config}"),
    )
    .on_hover_text("Choose a saved parameter map configuration");
    widgets::dropdown(ui, painter, dropdown, &dropdown_response, &current_config);
    egui::Popup::menu(&dropdown_response).show(|ui| {
        ui.set_min_width(dropdown.width().max(132.0));
        let default_chosen = device.map_active.is_none() && !custom;
        if menu::item(ui, "Default", default_chosen).clicked() {
            reset_typing(ui.ctx(), track, &device.at);
            actions.push(Action::new(
                "device.selectParameterMap",
                json!({ "track": track.0, "device": device.at.value() }),
            ));
            ui.close();
        }
        for (saved, _) in &device.map_configs {
            let chosen = device.map_active.as_deref() == Some(saved.as_str()) && !custom;
            if menu::item(ui, saved, chosen).clicked() {
                reset_typing(ui.ctx(), track, &device.at);
                actions.push(Action::new(
                    "device.selectParameterMap",
                    json!({ "track": track.0, "device": device.at.value(), "name": saved }),
                ));
                ui.close();
            }
        }
    });

    let config_id = config_name_id(track, &device.at);
    let mut config_name = ui.ctx().data(|data| data.get_temp::<String>(config_id)).unwrap_or_default();
    let active =
        device.map_active.as_ref().and_then(|active| device.map_configs.iter().find(|(name, _)| name == active));

    let delete_width = 48.0;
    let delete = Rect::from_min_size(Pos2::new(x - delete_width, cy - 9.0), Vec2::new(delete_width, 18.0));
    x = delete.left() - PAD;
    let delete_id = Id::unique((scope, "device-map-delete", track.0, &device.at));
    let delete_response = ui
        .add_enabled_ui(active.is_some(), |ui| {
            widgets::button_with_id(ui, painter, delete, delete_id, "Delete", "Delete mapping configuration", false)
        })
        .inner
        .on_hover_text("Delete the selected saved parameter map configuration");
    if delete_response.clicked()
        && let Some(saved_name) = &device.map_active
    {
        reset_typing(ui.ctx(), track, &device.at);
        actions.push(Action::new(
            "device.deleteParameterMap",
            json!({ "track": track.0, "device": device.at.value(), "name": saved_name }),
        ));
    }

    let modified = match active {
        Some((_, saved)) => &device.mapped_dials != saved,
        None => device.mapped_dials != device.map_candidates,
    };
    let typed_name = config_name.trim().to_owned();
    let save_name = if typed_name.is_empty() { device.map_active.clone() } else { Some(typed_name.clone()) };
    let save_width = 42.0;
    let save = Rect::from_min_size(Pos2::new(x - save_width, cy - 9.0), Vec2::new(save_width, 18.0));
    x = save.left() - PAD;
    let save_id = Id::unique((scope, "device-map-save", track.0, &device.at));
    let save_response = ui
        .add_enabled_ui(modified || !typed_name.is_empty(), |ui| {
            widgets::button_with_id(ui, painter, save, save_id, "Save", "Save mapping configuration", false)
        })
        .inner;
    let name_field = Rect::from_min_size(Pos2::new(x - 118.0, cy - 9.0), Vec2::new(118.0, 18.0));
    x = name_field.left() - PAD;
    let field_id = Id::unique((scope, "device-map-config-field", track.0, &device.at));
    let hint =
        save_name.as_deref().map(|name| format!("Overwrite {name}")).unwrap_or_else(|| "Configuration name".into());
    let config_edit = egui::TextEdit::singleline(&mut config_name)
        .id(field_id)
        .hint_text(hint.as_str())
        .desired_width(name_field.width());
    let config_response = widgets::text_input_at(ui, name_field, config_edit);
    config_response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Mapping configuration name"));
    ui.ctx().data_mut(|data| data.insert_temp(config_id, config_name.clone()));
    if save_response.clicked() {
        if let Some(saved_name) = save_name {
            actions.push(Action::new(
                "device.saveParameterMap",
                json!({ "track": track.0, "device": device.at.value(), "name": saved_name }),
            ));
            ui.ctx().data_mut(|data| data.remove::<String>(config_id));
        } else {
            ui.ctx().memory_mut(|memory| memory.request_focus(field_id));
        }
    }
    x
}

/// Draws the mapping editor controls right-to-left from `right` inside `header`; returns the
/// leftmost x they took. Configurations are always available; selecting a parameter adds its
/// order and Mapped controls.
#[allow(clippy::too_many_arguments)]
pub fn header_editor(
    ui: &mut Ui,
    painter: &egui::Painter,
    header: Rect,
    right: f32,
    scope: &str,
    track: TrackId,
    device: &DeviceBox,
    actions: &mut Vec<Action>,
) -> f32 {
    let font = theme::ui_font(theme::TEXT_SMALL);
    let muted = hint_ink();
    let cy = header.center().y;
    let selected =
        selected(ui.ctx(), track, &device.at).filter(|selected| device.map_candidates.iter().any(|id| id == selected));
    let mut x = if let Some(selected) = selected {
        let mapped = &device.mapped_dials;
        let position = mapped.iter().position(|id| id == &selected);
        let name = param_name(device, &selected);
        let mut x = right;

        // Mapped / disabled check box.
        let check_width = 17.0 + widgets::text_width(ui, "Mapped", font.clone()) + 4.0;
        let check = Rect::from_min_size(Pos2::new(x - check_width, cy - 8.0), Vec2::new(check_width, 16.0));
        x = check.left() - PAD;
        let check_response = widgets::check_box(
            ui,
            painter,
            check,
            Id::unique((scope, "device-map-mapped", track.0, &device.at)),
            "Mapped",
            position.is_some(),
        )
        .on_hover_text("Include this parameter in the controller's knob order");
        if check_response.clicked() {
            reset_typing(ui.ctx(), track, &device.at);
            let mut next = mapped.clone();
            if position.is_some() {
                next.retain(|id| id != &selected);
            } else {
                next.push(selected.clone());
            }
            set_map(actions, track, device, next);
        }

        // Dial order field: clicking a parameter focuses it, so typing a number moves the
        // parameter straight there. Typing a number for a disabled parameter enables it there.
        let field = Rect::from_min_size(Pos2::new(x - 38.0, cy - 9.0), Vec2::new(38.0, 18.0));
        x = field.left() - PAD;
        let label_rect = {
            let width = widgets::text_width(ui, "Order", font.clone());
            let rect = Rect::from_min_size(Pos2::new(x - width, cy - 8.0), Vec2::new(width, 16.0));
            x = rect.left() - PAD;
            rect
        };
        widgets::text_in(painter, label_rect, Align2::RIGHT_CENTER, "Order", font.clone(), muted);
        let order_id = order_field_id(track, &device.at);
        let draft_key = order_id.with("draft");
        let mut draft = ui.ctx().data(|data| data.get_temp::<String>(draft_key)).unwrap_or_default();
        let hint = position.map_or_else(|| "—".to_owned(), |index| (index + 1).to_string());
        let edit = egui::TextEdit::singleline(&mut draft).id(order_id).hint_text(hint).desired_width(field.width());
        let response = widgets::text_input_at(ui, field, edit)
            .on_hover_text("Type a controller dial position; click a parameter and type its number");
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Dial order"));
        let focus_key = order_id.with("focus");
        if ui.ctx().data(|data| data.get_temp::<bool>(focus_key).unwrap_or(false)) {
            response.request_focus();
            ui.ctx().data_mut(|data| data.insert_temp(focus_key, false));
        }
        if response.changed()
            && let Ok(order) = draft.trim().parse::<usize>()
            && let Some(next) = reordered_map(mapped, &selected, order, position)
        {
            set_map(actions, track, device, next);
        }
        ui.ctx().data_mut(|data| data.insert_temp(draft_key, draft));

        let width = widgets::text_width(ui, &name, font.clone()).min(110.0);
        let name_rect = Rect::from_min_size(Pos2::new(x - width, cy - 8.0), Vec2::new(width, 16.0));
        x = name_rect.left() - PAD;
        let clipped = painter.with_clip_rect(name_rect.intersect(painter.clip_rect()));
        widgets::text_in(&clipped, name_rect, Align2::RIGHT_CENTER, &name, font, title_ink());
        x
    } else {
        let text = "Select a parameter to map";
        let width = widgets::text_width(ui, text, font.clone());
        let rect = Rect::from_min_size(Pos2::new(right - width, cy - 8.0), Vec2::new(width, 16.0));
        widgets::text_in(painter, rect, Align2::RIGHT_CENTER, text, font, muted);
        rect.left() - PAD
    };
    x = config_controls(ui, painter, header, x, scope, track, device, actions);
    x
}

/// Draws the mapping overlay on a control: a faint tint, a selected outline, and the controller
/// dial number (or a dash when disabled) as a small badge at its top-right corner. `compact`
/// draws the closed device panel's slightly darker accent treatment.
pub fn paint_overlay(painter: &egui::Painter, bounds: Rect, position: Option<usize>, selected: bool, compact: bool) {
    let look = MAPPING_OVERLAY.attr(crate::kit::element::Selected, selected).look();
    let accent = if compact { look.accent().gamma_multiply(0.72) } else { look.accent() };
    let border = if compact { look.border().gamma_multiply(0.85) } else { look.border() };
    let tint = look.accent().gamma_multiply(if selected {
        if compact { 0.20 } else { 0.26 }
    } else if compact {
        0.07
    } else {
        0.10
    });
    painter.rect_filled(bounds, 2.0, look.background_or(tint));
    if selected {
        painter.rect_stroke(bounds.shrink(0.5), 2.0, Stroke::new(1.5, border), egui::StrokeKind::Inside);
    }
    let badge = Rect::from_min_size(Pos2::new(bounds.right() - 22.0, bounds.top() + 2.0), Vec2::new(20.0, 14.0));
    let (fill, ink) = match position {
        Some(_) => (accent, theme::text_on(accent)),
        None => (crate::detail::detail_fill("panel"), look.color()),
    };
    painter.rect_filled(badge, 3.0, fill);
    painter.rect_stroke(badge, 3.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    let label = position.map_or_else(|| "–".to_owned(), |index| (index + 1).to_string());
    let font = theme::ui_font(theme::TEXT_TINY);
    let galley = painter.layout_no_wrap(label, font, ink);
    let at = Pos2::new(badge.center().x - galley.size().x / 2.0, badge.center().y - galley.size().y / 2.0);
    crate::kit::widgets::paint_text(painter, at, galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_an_order_places_a_disabled_parameter_at_the_end() {
        let mapped = vec!["volume".to_owned()];
        assert_eq!(
            reordered_map(&mapped, "filter_freq", 2, None),
            Some(vec!["volume".to_owned(), "filter_freq".to_owned()]),
            "order 2 appends after the one mapped dial"
        );
        assert_eq!(
            reordered_map(&mapped, "filter_freq", 99, None),
            Some(vec!["volume".to_owned(), "filter_freq".to_owned()]),
            "past the end clamps to the end"
        );
        assert_eq!(
            reordered_map(&mapped, "filter_freq", 1, None),
            Some(vec!["filter_freq".to_owned(), "volume".to_owned()])
        );
        assert_eq!(reordered_map(&mapped, "volume", 1, Some(0)), None, "same position changes nothing");
        let two = vec!["filter_freq".to_owned(), "volume".to_owned()];
        assert_eq!(
            reordered_map(&two, "volume", 1, Some(1)),
            Some(vec!["volume".to_owned(), "filter_freq".to_owned()]),
            "moving a mapped dial to position 1"
        );
    }
}
