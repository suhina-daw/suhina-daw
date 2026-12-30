// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A device's parameters drawn in its panel: cells, knobs, switches and their layout.

use super::*;

pub(super) fn format_value(value: f64) -> String {
    if !value.is_finite() {
        return "-".into();
    }
    let text = widgets::fixed(value, 2);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// An `.sd` color.
pub(super) fn rgb([r, g, b]: [u8; 3]) -> egui::Color32 {
    egui::Color32::from_rgb(r, g, b)
}

/// One parameter in its cell `row`: its panel color, its label, its control and its value, as
/// its `ui` fields say. A change is one `device.setParam`.
#[allow(clippy::too_many_arguments)]
pub(super) fn parameter_cell(
    ui: &mut Ui,
    painter: &egui::Painter,
    row: Rect,
    parameter: &GraphParameter,
    track: TrackId,
    at: &DeviceAt,
    actions: &mut Vec<Action>,
    modulated: Option<&crate::detail::detail_view::ModulatedParamBox>,
    mapping: Option<&crate::detail::lfo_modulation::Armed>,
) {
    let themed = themed_ui(parameter);
    let style = &themed;
    let family = if style.monospace { egui::FontFamily::Monospace } else { egui::FontFamily::Proportional };
    let font = egui::FontId::new(style.font_size, family);
    // A parameter's name and value, `device-control[kind="name"]` and `[kind="value"]`, where the
    // device gives no text color.
    let foreground = style
        .text_color
        .map_or_else(|| crate::kit::element::DEVICE_CONTROL.attribute("kind", "name").look().color(), rgb);
    let radius = match style.shape {
        ControlShape::Square => 0.0,
        ControlShape::Pill => 128.0,
        ControlShape::Rounded => style.corner_radius,
    };
    let cell = row;
    if let Some(color) = style.panel_color {
        painter.rect_filled(cell, radius, rgb(color));
    }
    let target_only = mapping.is_some() && modulated.is_none();
    if target_only {
        let accent = crate::detail::device_canvas::colors().accent;
        crate::detail::lfo_modulation::paint_target_fill(painter, cell, accent);
    }
    let live_readout =
        modulated.is_some() && parameter.modulation.is_some_and(|m| m.effective.is_finite()) && style.show_value;
    let reserve_bottom = if live_readout && style.label_position != LabelPosition::Top { 16.0 } else { 0.0 };
    let row = cell.shrink(4.0);
    let content = Rect::from_min_max(row.min, Pos2::new(row.right(), (row.bottom() - reserve_bottom).max(row.top())));
    let name_rect = match style.label_position {
        LabelPosition::Left => Rect::from_min_size(content.min, Vec2::new(content.width() * 0.34, content.height())),
        LabelPosition::Top => Rect::from_min_size(content.min, Vec2::new(content.width(), style.font_size + 4.0)),
        LabelPosition::Hidden => Rect::from_min_size(content.min, Vec2::ZERO),
    };
    if style.label_position != LabelPosition::Hidden {
        let align =
            if style.label_position == LabelPosition::Top { Align2::CENTER_CENTER } else { Align2::LEFT_CENTER };
        let name = if style.group.is_empty() {
            parameter.name.clone()
        } else {
            format!("{} / {}", style.group, parameter.name)
        };
        widgets::text_in(painter, name_rect, align, &name, font.clone(), foreground);
    }
    let value_height = if style.show_value && style.label_position == LabelPosition::Top {
        style.font_size + 4.0 + if live_readout { style.font_size + 8.0 } else { 0.0 }
    } else {
        0.0
    };
    // `device value { width }` sets the value's column; it never takes more than half the row.
    let sheet_value = {
        let value = crate::kit::element::VALUE.enter();
        value.style().and_then(|c| c.width)
    };
    let value_width = if style.show_value && value_height == 0.0 {
        sheet_value.map_or((row.width() * 0.24).min(80.0), |w| w.clamp(0.0, row.width() / 2.0))
    } else {
        0.0
    };
    let control_min = match style.label_position {
        LabelPosition::Left => Pos2::new(name_rect.right(), row.top()),
        LabelPosition::Top => Pos2::new(row.left(), name_rect.bottom()),
        LabelPosition::Hidden => content.min,
    };
    let slider_rect =
        Rect::from_min_max(control_min, Pos2::new(content.right() - value_width, content.bottom() - value_height));
    // The value under the control or in a column beside it.
    let value_place = style.show_value.then(|| {
        if value_height > 0.0 {
            (Rect::from_min_max(Pos2::new(content.left(), slider_rect.bottom()), content.max), Align2::CENTER_CENTER)
        } else {
            (Rect::from_min_max(Pos2::new(slider_rect.right(), control_min.y), content.max), Align2::RIGHT_CENTER)
        }
    });
    let mapped_tip = modulated.map(|mapped| {
        let live = parameter.modulation.map_or_else(String::new, |m| {
            crate::detail::lfo_modulation::live_suffix(Some(m.effective), m.clamped, &parameter.unit)
        });
        format!(
            "{} base {:.2}{live} is driven by {} (LFO slot {}) — drag to move its base; click for the mapping menu",
            parameter.name, parameter.value, mapped.source_name, mapped.slot
        )
    });
    let tooltip = mapped_tip.as_deref().unwrap_or(&style.tooltip);
    let mut value = parameter.value;
    // A parameter a macro maps follows the macro (`macro_map`): its control is drawn disabled,
    // showing the macro's value, and takes no drag or typing of its own.
    let targets = crate::detail::macro_map::of(ui.ctx(), track, at);
    let macro_mapped = targets.as_ref().is_some_and(|t| t.mapping(&parameter.id).is_some());
    let response = (parameter.min < parameter.max).then(|| {
        let builder = egui::UiBuilder::new()
            .max_rect(slider_rect)
            .layout(egui::Layout::centered_and_justified(egui::Direction::TopDown));
        ui.scope_builder(builder, |ui| {
            ui.style_mut().override_font_id = Some(font.clone());
            let accent = style.accent.map(rgb);
            let visuals = ui.visuals_mut();
            visuals.override_text_color = Some(foreground);
            if let Some(accent) = accent {
                visuals.selection.bg_fill = accent;
                visuals.widgets.active.bg_fill = accent;
                visuals.widgets.hovered.bg_stroke.color = accent;
                visuals.widgets.active.fg_stroke.color = accent;
            }
            for widget in [&mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active] {
                widget.corner_radius = egui::CornerRadius::same(radius as u8);
                if let Some(background) = style.background {
                    widget.bg_fill = rgb(background);
                    widget.weak_bg_fill = widget.bg_fill;
                }
                if let Some(accent) = accent {
                    widget.fg_stroke.color = accent;
                }
            }
            ui.set_clip_rect(ui.clip_rect().intersect(slider_rect));
            ui.spacing_mut().slider_width = if parameter.control == ParameterControl::VerticalSlider {
                slider_rect.height()
            } else {
                slider_rect.width()
            };
            ui.push_id((&parameter.id, at, track.0), |ui| {
                let previous = value;
                let typed_at = value_place.map(|(rect, _)| rect);
                let mut response = ui
                    .add_enabled_ui(!macro_mapped, |ui| {
                        parameter_widget(ui, parameter, slider_rect, accent, typed_at, modulated.is_some(), &mut value)
                    })
                    .inner;
                if response.double_clicked() {
                    value = parameter.default;
                }
                if value != previous {
                    response.mark_changed();
                }
                response
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, !macro_mapped, &parameter.name));
                if macro_mapped {
                    // A disabled control takes no clicks: this one takes the right-click that
                    // unmaps it.
                    let menu = ui.interact(
                        slider_rect,
                        egui::Id::unique(("macro-menu", track.0, at, &parameter.id)),
                        egui::Sense::click(),
                    );
                    let tip = targets.as_ref().and_then(|t| t.mapping(&parameter.id)).map(|m| m.name.clone());
                    let mut tip = format!("Follows {}; right-click to unmap it", tip.unwrap_or_default());
                    if modulated.is_some() {
                        tip.push_str(" — ");
                        tip.push_str(tooltip);
                    }
                    return menu.on_hover_text(tip);
                }
                response.on_hover_text(tooltip)
            })
            .inner
        })
        .inner
    });
    // A plain click opens the mapping menu instead of jumping a mapped slider; drags, typing,
    // keys and a double-click reset still edit the base anchor.
    let click_only = response.as_ref().is_some_and(|r| r.clicked() && !r.dragged() && !r.double_clicked());
    if modulated.is_some() && click_only {
        value = parameter.value;
        if let Some(response) = &response {
            // A DragValue number keeps its focus so click-to-type still works; every other value
            // control lets the key ownership go so arrows and Escape reach the mapping menu.
            if parameter.control != ParameterControl::Number {
                widgets::release_value_keys(ui.ctx(), response.id);
                response.surrender_focus();
            }
        }
    }
    let preview_modulation = crate::detail::lfo_modulation::modulation_at_base(
        parameter.shape(),
        parameter.modulation,
        parameter.value,
        value,
    );
    let knob_control = matches!(parameter.control, ParameterControl::Knob | ParameterControl::LogKnob)
        || (matches!(
            parameter.control,
            ParameterControl::Slider | ParameterControl::LogSlider | ParameterControl::Integer
        ) && slider_as_knob());
    let knob_arc = knob_control
        .then(|| {
            let diameter = slider_rect.width().min(slider_rect.height()).max(8.0);
            crate::detail::lfo_modulation::KnobArc::around(slider_rect.center(), diameter * 9.0 / 22.0, cell)
        })
        .flatten();
    let mut live_in_value_column = false;
    if let Some((rect, align)) = value_place {
        let color = style
            .text_color
            .map_or_else(|| crate::kit::element::DEVICE_CONTROL.attribute("kind", "value").look().color(), rgb);
        let live = modulated
            .and(preview_modulation)
            .map(|m| crate::detail::lfo_modulation::live_readout_text(Some(m.effective), m.clamped, &parameter.unit))
            .unwrap_or_default();
        if !live.is_empty() && rect.height() >= 18.0 {
            let top = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.center().y));
            let bottom = Rect::from_min_max(Pos2::new(rect.left(), rect.center().y), rect.max);
            widgets::text_in(painter, top, align, &value_text(parameter, value), font.clone(), color);
            widgets::text_in(
                painter,
                bottom,
                align,
                &live,
                theme::ui_font(theme::TEXT_TINY),
                crate::detail::device_canvas::colors().accent,
            );
            live_in_value_column = true;
        } else {
            widgets::text_in(painter, rect, align, &value_text(parameter, value), font, color);
        }
    }
    if let Some(mapped) = modulated {
        // Keep the base control and its value; show the live modulation beside it.
        let colors = crate::detail::device_canvas::colors();
        crate::detail::lfo_modulation::paint_modulation_indicator(
            painter,
            cell,
            parameter.shape(),
            value,
            preview_modulation,
            knob_arc,
            0,
            colors.accent,
            colors.border,
        );
        if live_in_value_column {
            // The base value and live line share the value column; nothing overlays the cell.
        } else if reserve_bottom > 0.0 {
            let strip = Rect::from_min_max(
                Pos2::new(row.left(), row.bottom() - reserve_bottom),
                Pos2::new(row.right(), row.bottom()),
            );
            crate::detail::lfo_modulation::paint_live_readout_in(
                painter,
                strip,
                preview_modulation,
                &parameter.unit,
                colors.accent,
                crate::kit::style_class::surface_or(colors.panel_background),
            );
        } else {
            crate::detail::lfo_modulation::paint_live_readout(
                painter,
                cell,
                preview_modulation,
                &parameter.unit,
                colors.accent,
                crate::kit::style_class::surface_or(colors.panel_background),
                0,
            );
        }
        if let Some(marker) = crate::detail::lfo_modulation::map_marker(ui.ctx(), track, at, mapped) {
            crate::detail::lfo_modulation::paint_map_mode_marker(
                painter,
                cell,
                marker,
                colors.accent,
                colors.text_secondary,
                crate::kit::style_class::surface_or(colors.panel_background),
            );
        }
    }
    if let Some(armed) = mapping.filter(|_| modulated.is_none()) {
        let accent = crate::detail::device_canvas::colors().accent;
        crate::detail::lfo_modulation::paint_target_frame(painter, cell, accent);
        crate::detail::lfo_modulation::target_click(
            ui,
            cell,
            ui.scope_id().with(("lfo-map-target", track.0, &at.0, &parameter.id)),
            track,
            at,
            &parameter.id,
            &parameter.name,
            armed,
            actions,
        );
    }
    if let Some(mapped) = modulated
        && let Some(response) = response.as_ref()
    {
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::SpinButton,
                !macro_mapped,
                format!("{} mapped by LFO", parameter.name),
            )
        });
        crate::detail::lfo_modulation::mapped_popup(response, mapped, &parameter.name, track, actions);
    }
    // A parameter a macro maps follows the macro (`macro_map`): marked, its own moves send
    // nothing, and its right-click unmaps it; any other's offers Map to macro.
    if let (Some(targets), Some(response)) = (&targets, &response) {
        if macro_mapped {
            crate::detail::macro_map::mark(painter, slider_rect, crate::detail::device_canvas::colors().accent);
        }
        crate::detail::macro_map::menu(response, track, targets, &[(&parameter.id, &parameter.name)], actions);
    }
    if !target_only && !macro_mapped && response.as_ref().is_some_and(|r| r.changed() || r.drag_stopped()) {
        let suppress_mapped_click = modulated.is_some() && click_only;
        if !suppress_mapped_click {
            // Every frame of a drag, its last too, is one gesture; the window ends it on mouse up.
            let gesture = crate::interaction::commands::gesture(format_args!(
                "param:{}:{}:{}",
                track.0,
                at.value(),
                parameter.id
            ));
            actions.push(Action::new(
                "device.setParam",
                json!({ "track": track.0, "device": at.value(), "param": parameter.id, "value": value, "gesture": gesture }),
            ));
        }
    }
}

/// The text beside a parameter's control at `value`: a choice's label, the device's own text
/// for the value it listed, or the number with its unit.
pub(super) fn value_text(parameter: &GraphParameter, value: f64) -> String {
    if matches!(parameter.control, ParameterControl::Choice | ParameterControl::Radio) {
        parameter.ui.options.get(value as usize).cloned().unwrap_or_default()
    } else if !parameter.text.is_empty() && value == parameter.value {
        parameter.text.clone()
    } else if parameter.unit == "key" {
        crate::interaction::key_name::key_name(value.round().clamp(0.0, 127.0) as u8)
    } else {
        format!("{} {}", widgets::fixed(value, parameter.ui.decimals), parameter.unit).trim().to_owned()
    }
}

/// The control `parameter.control` names, in `rect`, editing `value`. A knob shows a number typed
/// into it over `typed_at`, the value's text, where the cell shows one.
pub(super) fn parameter_widget(
    ui: &mut Ui,
    parameter: &GraphParameter,
    rect: Rect,
    accent: Option<egui::Color32>,
    typed_at: Option<Rect>,
    mapped: bool,
    value: &mut f64,
) -> egui::Response {
    let style = &parameter.ui;
    match parameter.control {
        ParameterControl::Toggle => {
            let checked = *value >= 0.5;
            // The tick box in the middle of its cell (its mark is 6 points in from its left edge).
            let cell = Rect::from_center_size(rect.center(), egui::Vec2::new(12.0, rect.height().min(18.0)));
            let id = ui.scope_id().with("kit-check");
            let response = widgets::check_box(ui, ui.painter(), cell, id, "", checked);
            // Only a click writes: a value automation plays between off and on stays as it is.
            if response.clicked() {
                *value = f64::from(!checked);
            }
            response
        }
        ParameterControl::Button => {
            let response = crate::kit::controls::choice_word(ui, &parameter.name, &parameter.name, *value >= 0.5);
            if response.clicked() {
                *value = if *value >= 0.5 { 0.0 } else { 1.0 };
            }
            response
        }
        ParameterControl::Choice => {
            widgets::combo_box(
                ui,
                egui::ComboBox::from_id_salt("choice")
                    .selected_text(style.options.get(*value as usize).map_or("", String::as_str))
                    .width(rect.width()),
                |ui| {
                    for (i, label) in style.options.iter().enumerate() {
                        let chosen = *value == i as f64;
                        if crate::kit::menu::item(ui, label, chosen).clicked() {
                            *value = i as f64;
                            ui.close();
                        }
                    }
                },
            )
            .response
        }
        ParameterControl::Radio => {
            ui.vertical_centered(|ui| {
                for (i, label) in style.options.iter().enumerate() {
                    if crate::kit::controls::choice(ui, label, *value == i as f64).clicked() {
                        *value = i as f64;
                    }
                }
            })
            .response
        }
        ParameterControl::Number => widgets::number_input(
            ui,
            None,
            egui::DragValue::new(value)
                .range(parameter.min..=parameter.max)
                .speed(if style.step > 0.0 {
                    style.step
                } else {
                    (parameter.max - parameter.min) / widgets::PARAMETER_DRAG_PIXELS
                })
                .max_decimals(style.decimals),
        ),
        ParameterControl::Knob | ParameterControl::LogKnob => knob(ui, parameter, rect, accent, typed_at, value),
        // `slider { appearance: knob }` draws a slider as a knob.
        ParameterControl::Slider | ParameterControl::LogSlider | ParameterControl::Integer if slider_as_knob() => {
            knob(ui, parameter, rect, accent, typed_at, value)
        }
        ParameterControl::VerticalSlider => {
            let rect = Rect::from_center_size(rect.center(), Vec2::new(ui.spacing().interact_size.y, rect.height()));
            let mut slider_ui =
                ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Center)));
            let slider = slider_ui.add(
                egui::Slider::new(value, parameter.min..=parameter.max)
                    .clamping(egui::SliderClamping::Edits)
                    .vertical()
                    .show_value(false)
                    .trailing_fill(style.accent.is_some())
                    .max_decimals(style.decimals)
                    .step_by(style.step),
            );
            // Override egui's drag-only slider with a click-and-drag gesture that decides between
            // a click and a drag: a mapped control's plain click opens its menu without writing
            // the base, while a real drag still edits it.
            let hit = slider_ui.interact(slider.rect, slider.id.with("click"), Sense::click_and_drag());
            let mut slider = slider.union(hit.clone());
            if vertical_slider_gesture(&hit, slider.rect, parameter, mapped, value) {
                slider.mark_changed();
            }
            slider
        }
        control if themed_slider() => themed_slider_widget(ui, parameter, rect, control, value),
        // Edits clamping: the slider rounds a value to its step and decimals only when it is
        // edited, not every time it is drawn, so a value automation plays between steps is not
        // sent back as an edit (which turns the lane off).
        control => {
            let step = if control == ParameterControl::Integer { 1.0 } else { style.step };
            let slider = ui.add(
                egui::Slider::new(value, parameter.min..=parameter.max)
                    .clamping(egui::SliderClamping::Edits)
                    .show_value(false)
                    .trailing_fill(style.accent.is_some())
                    .max_decimals(style.decimals)
                    .logarithmic(control == ParameterControl::LogSlider)
                    .step_by(step),
            );
            // Over the slider, which only draws: a drag holds the pointer, as a knob's does.
            let hit = ui.interact(slider.rect, slider.id.with("drag"), Sense::click_and_drag());
            let log = control == ParameterControl::LogSlider && parameter.min > 0.0;
            let mut slider = slider.union(hit.clone());
            if slider_gesture(ui, &hit, slider.rect, slider.rect.height(), parameter, log, step, value) {
                slider.mark_changed();
            }
            slider
        }
    }
}

/// Position on a generated knob or slider, including its default stop.
fn parameter_position(parameter: &GraphParameter, value: f64, logarithmic: bool) -> f64 {
    let (min, max) = (parameter.min, parameter.max);
    if logarithmic { (value / min).ln() / (max / min).ln() } else { (value - min) / (max - min).max(f64::EPSILON) }
}

/// A click or drag on a vertical slider: a click sets the value at the pointer unless the control
/// is mapped (where a plain click opens its mapping menu), and a drag moves the value to the
/// pointer position, rounded to the parameter's step.
fn vertical_slider_gesture(
    hit: &egui::Response,
    rect: Rect,
    parameter: &GraphParameter,
    mapped: bool,
    value: &mut f64,
) -> bool {
    if !(hit.dragged_by(egui::PointerButton::Primary) || (hit.clicked() && !mapped)) {
        return false;
    }
    let Some(pointer) = hit.interact_pointer_pos() else { return false };
    let position = f64::from(((rect.bottom() - pointer.y) / rect.height().max(1.0)).clamp(0.0, 1.0));
    let default = parameter_position(parameter, parameter.default, false);
    let mut next = if hit.dragged()
        && parameter.drag_at_default(position, default, f64::from(rect.height()), hit.ctx.input(|i| i.modifiers.shift))
    {
        parameter.default
    } else {
        parameter.min + position * (parameter.max - parameter.min)
    };
    if parameter.ui.step > 0.0 {
        next = (parameter.min + ((next - parameter.min) / parameter.ui.step).round() * parameter.ui.step)
            .clamp(parameter.min, parameter.max);
    }
    let changed = next != *value;
    *value = next;
    changed
}

/// Whether the theme draws parameter sliders as knobs (`slider { appearance: knob }`).
pub(crate) fn slider_as_knob() -> bool {
    let slider = crate::kit::element::SLIDER.enter();
    crate::kit::style_class::knob_preference(&slider, false)
}

/// A click or drag on a horizontal slider in `rect`, `handle` wide, as a fader's: a click sets the
/// value there; a drag from the handle moves it as far as the pointer moves, the pointer hidden and
/// held, so past either end it waits and turns back at once, and on release the pointer is on the
/// handle (Shift: ten times finer). Whether the value changed.
#[allow(clippy::too_many_arguments)]
fn slider_gesture(
    ui: &Ui,
    hit: &egui::Response,
    rect: Rect,
    handle: f32,
    parameter: &GraphParameter,
    logarithmic: bool,
    step: f64,
    value: &mut f64,
) -> bool {
    let (min, max) = (parameter.min, parameter.max);
    let travel = (rect.width() - handle).max(1.0);
    let at_pointer = |x: f32| f64::from(((x - rect.left() - handle / 2.0) / travel).clamp(0.0, 1.0));
    let held_id = hit.id.with("position");
    let dragging = hit.dragged_by(egui::PointerButton::Primary);
    let mut stopped = false;
    let position = if dragging {
        let current = parameter_position(parameter, *value, logarithmic);
        let held = ui.ctx().data(|d| d.get_temp::<f64>(held_id)).filter(|_| !hit.drag_started());
        let from = held.unwrap_or_else(|| {
            let press = ui.input(|i| i.pointer.press_origin()).map_or(rect.center().x, |p| p.x);
            let on_handle = (f64::from(press - rect.left() - handle / 2.0) / f64::from(travel) - current).abs()
                * f64::from(travel)
                <= f64::from(handle);
            if on_handle { current.clamp(0.0, 1.0) } else { at_pointer(press) }
        });
        let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        let moved = f64::from(widgets::value_drag_delta(ui, hit).x / travel) * fine;
        let position = (from + moved).clamp(0.0, 1.0);
        ui.ctx().data_mut(|d| d.insert_temp(held_id, position));
        let default = parameter_position(parameter, parameter.default, logarithmic);
        stopped = parameter.drag_at_default(position, default, f64::from(travel), fine < 1.0);
        let position = if stopped { default } else { position };
        let back = rect.left() + handle / 2.0 + travel * position as f32;
        widgets::value_drag_returns_to(ui.ctx(), Pos2::new(back, rect.center().y));
        position
    } else if hit.clicked() {
        let Some(pointer) = hit.interact_pointer_pos() else {
            return false;
        };
        at_pointer(pointer.x)
    } else {
        return false;
    };
    let mut next = if stopped {
        parameter.default
    } else if logarithmic {
        min * (max / min).powf(position)
    } else {
        min + position * (max - min)
    };
    if step > 0.0 {
        next = (min + ((next - min) / step).round() * step).clamp(min, max);
    }
    let changed = next != *value;
    *value = next;
    changed
}

/// Whether the theme gives sliders parts of their own: `slider-rail`, `slider-fill` or
/// `slider-handle` with a background, or `slider.rail` / `slider.fill` / `slider.handle` artwork.
pub(crate) fn themed_slider() -> bool {
    use crate::kit::element::{SLIDER, SLIDER_FILL, SLIDER_HANDLE, SLIDER_RAIL};
    let _slider = SLIDER.enter();
    [SLIDER_RAIL, SLIDER_FILL, SLIDER_HANDLE]
        .into_iter()
        .any(|part| part.enter().style().is_some_and(|c| c.authored.background || c.has_gradient()))
        || ["slider.rail", "slider.fill", "slider.handle"].into_iter().any(crate::kit::skin::has_own)
}

/// A parameter slider drawn from the theme's parts: the rail (`slider-rail`, `height` its
/// thickness), the fill up to the value (`slider-fill`) and the handle (`slider-handle`,
/// `width`), each also as artwork. Dragged sideways, back to its default on a double click.
fn themed_slider_widget(
    ui: &mut Ui,
    parameter: &GraphParameter,
    rect: Rect,
    control: ParameterControl,
    value: &mut f64,
) -> egui::Response {
    use crate::kit::skin::{self, State};
    let logarithmic = control == ParameterControl::LogSlider && parameter.min > 0.0 && parameter.max > parameter.min;
    let height = ui.spacing().interact_size.y.min(rect.height()).max(8.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(rect.width(), height), Sense::click_and_drag());
    // `slider[kind="parameter"]`: the parts it is drawn from are inside it.
    let slider_el = crate::kit::element::SLIDER.attribute("kind", "parameter").response(&response).enter();
    widgets::value_drag_pointer(ui.ctx(), &response, &slider_el);
    let handle_width = {
        let handle = crate::kit::element::SLIDER_HANDLE.enter();
        handle.style().and_then(|c| c.width).unwrap_or(8.0).clamp(2.0, rect.width().max(2.0))
    };
    let travel = (rect.width() - handle_width).max(1.0);
    let step = if control == ParameterControl::Integer { 1.0 } else { parameter.ui.step };
    slider_gesture(ui, &response, rect, handle_width, parameter, logarithmic, step, value);
    let position = parameter_position(parameter, *value, logarithmic).clamp(0.0, 1.0) as f32;
    let state = State::response(&response, false);
    let painter = ui.painter_at(rect);
    let rail = {
        let rail_el = crate::kit::element::SLIDER_RAIL.enter();
        let thickness = rail_el.thickness_or(4.0).clamp(1.0, rect.height());
        let rail = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), thickness));
        if !(skin::has_own("slider.rail")
            && skin::paint_as(&rail_el, &painter, rail, "slider.rail", state, rail_el.color()))
        {
            rail_el.paint_with(
                &painter,
                rail,
                crate::kit::element::Native { radius: thickness / 2.0, fill: rail_el.background() },
            );
        }
        rail
    };
    let at = rect.left() + handle_width / 2.0 + travel * position;
    {
        let fill_el = crate::kit::element::SLIDER_FILL.enter();
        let fill = Rect::from_min_max(rail.min, Pos2::new(at, rail.bottom()));
        if fill.width() >= 1.0
            && !(skin::has_own("slider.fill")
                && skin::paint_as(&fill_el, &painter, fill, "slider.fill", state, fill_el.color()))
        {
            fill_el.paint_with(
                &painter,
                fill,
                crate::kit::element::Native { radius: rail.height() / 2.0, fill: fill_el.background() },
            );
        }
    }
    {
        let handle_el = crate::kit::element::SLIDER_HANDLE.response(&response).enter();
        let handle = Rect::from_center_size(Pos2::new(at, rect.center().y), Vec2::new(handle_width, rect.height()));
        if !(skin::has_own("slider.handle")
            && skin::paint_as(&handle_el, &painter, handle, "slider.handle", state, handle_el.color()))
        {
            handle_el.paint_with(
                &painter,
                handle,
                crate::kit::element::Native { radius: 2.0, fill: handle_el.background() },
            );
        }
    }
    response
}

/// A knob in `rect`, logarithmic for a `LogKnob`: dragged up and down (finer with Shift, with the pointer hidden),
/// stepped by the arrow keys once clicked, back to its default on a double click. A number typed
/// into it shows over `typed_at` (its value's text) where given, else over the knob.
pub(super) fn knob(
    ui: &mut Ui,
    parameter: &GraphParameter,
    rect: Rect,
    accent: Option<egui::Color32>,
    typed_at: Option<Rect>,
    value: &mut f64,
) -> egui::Response {
    let style = &parameter.ui;
    let (min, max) = (parameter.min, parameter.max);
    let logarithmic = parameter.control == ParameterControl::LogKnob;
    // `device knob { width }` (or height) sets the knob's size, within its cell; with
    // `--suhina-param-row` taller rows give it room. Its `accent-color` colors its ring and
    // pointer, unless the device gives an accent of its own.
    let (themed, sheet_accent, hides_pointer) = {
        let knob = crate::kit::element::KNOB.enter();
        let hides = crate::kit::style_class::drag_hides_pointer(&knob, widgets::drag_hides_pointer(ui.ctx()));
        let computed = knob.style();
        (
            computed.as_ref().and_then(|c| c.width.or(c.height)),
            computed.filter(|c| c.authored.accent).map(|c| c.accent),
            hides,
        )
    };
    // Where neither the device nor the theme colors it: its disc `device-control[kind="knob"]`'s
    // `background-color`, its ring its `color` and its pointer its `accent-color`.
    let plain = crate::kit::element::DEVICE_CONTROL.attribute("kind", "knob").look();
    let accent = accent.or(sheet_accent);
    let room = rect.width().min(rect.height()).max(8.0);
    let size = themed.map_or(room, |s| s.clamp(8.0, room));
    let (rect, mut response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    widgets::value_drag_hides(ui.ctx(), &response, hides_pointer);
    if response.clicked() {
        response.request_focus();
    }
    if response.double_clicked() {
        *value = parameter.default;
    }
    // Clicked, it takes the arrows and a typed number as every value control does, until a click
    // elsewhere (`widgets::value_keys`): in a docked panel the window takes egui's focus from all
    // but text fields, so the focus alone never brought it the keys there. A device's own window
    // keeps the focus, which brings it Left and Right too.
    let (steps, shift_keys, typed) = widgets::value_keys_at(ui, &response, typed_at.unwrap_or(response.rect));
    let sideways = if response.has_focus() {
        ui.input(|i| i32::from(i.key_pressed(egui::Key::ArrowRight)) - i32::from(i.key_pressed(egui::Key::ArrowLeft)))
    } else {
        0
    };
    let direction = steps + sideways;
    if direction != 0 {
        // A parameter in semitones (a pitch, a range) steps a semitone, and with Shift an octave,
        // as the clip panel's pitch and a canvas's semitone dial do.
        let shift = shift_keys || ui.input(|i| i.modifiers.shift);
        let step = if parameter.unit == "st" {
            if shift { widgets::OCTAVE } else { 1.0 }
        } else if style.step > 0.0 {
            style.step
        } else {
            (max - min) * 0.01
        };
        *value = (*value + f64::from(direction) * step).clamp(min, max);
        response.mark_changed();
    }
    if let Some(number) = typed.and_then(|t| t.trim().replace(',', ".").parse::<f64>().ok()).filter(|v| v.is_finite()) {
        *value = number.clamp(min, max);
        response.mark_changed();
    }
    let mut position = parameter_position(parameter, *value, logarithmic);
    if response.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
        let delta = f64::from(widgets::value_drag_delta(ui, &response).y) / widgets::PARAMETER_DRAG_PIXELS * fine;
        let held_id = response.id.with("position");
        let held = ui.data(|d| d.get_temp::<f64>(held_id)).filter(|_| !response.drag_started());
        position = (held.unwrap_or(position) - delta).clamp(0.0, 1.0);
        ui.data_mut(|d| d.insert_temp(held_id, position));
        let default = parameter_position(parameter, parameter.default, logarithmic);
        *value = if parameter.drag_at_default(position, default, widgets::PARAMETER_DRAG_PIXELS, fine < 1.0) {
            position = default;
            parameter.default
        } else if logarithmic {
            min * (max / min).powf(position)
        } else {
            min + position * (max - min)
        };
        response.mark_changed();
    }
    let center = rect.center();
    let radius = size * 9.0 / 22.0;
    let background = style.background.map_or_else(|| plain.background(), rgb);
    let border = egui::Stroke::new(1.0, accent.unwrap_or_else(|| plain.color()));
    let painter = ui.painter();
    if style.shape == ControlShape::Square {
        let square = Rect::from_center_size(center, Vec2::splat(radius * 2.0));
        painter.rect_filled(square, 0.0, background);
        painter.rect_stroke(square, 0.0, border, egui::StrokeKind::Inside);
    } else {
        painter.circle_filled(center, radius, background);
        painter.circle_stroke(center, radius, border);
    }
    let angle = (-135.0 + 270.0 * position as f32).to_radians();
    let tip = center + Vec2::new(angle.sin(), -angle.cos()) * (radius - 1.0);
    painter.line_segment([center, tip], egui::Stroke::new(1.5, accent.unwrap_or_else(|| plain.accent())));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, &parameter.name));
    response
}

/// The Clip / Devices switch in `rect`: two equal parts 1 px apart, the one on light
/// (`docs/design/components.md` › Clip properties). Returns the part clicked, when it was off.
/// With `both` the two are on (the stacked devices beside the editor), and Devices clicked again
/// closes them, as Clip does.
pub(super) fn switch(ui: &Ui, painter: &egui::Painter, rect: Rect, showing: Showing, both: bool) -> Option<Showing> {
    let part = (rect.width() - 1.0) / 2.0;
    let mut picked = None;
    for (index, (text, value)) in [("Clip", Showing::Clip), ("Devices", Showing::Devices)].into_iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(rect.left() + index as f32 * (part + 1.0), rect.top()),
            Vec2::new(part, rect.height()),
        );
        let response =
            widgets::button_area(ui, cell, egui::Id::unique(("detail-switch", index)), format!("Show {text}"));
        let on = both || value == showing;
        if response.clicked() && value != showing {
            picked = Some(value);
        } else if response.clicked() && both {
            picked = Some(Showing::Clip);
        }
        // `editor-tab` (`[checked]` for the one shown), `#tab-clip` and `#tab-devices`.
        let tab = format!("tab-{}", text.to_ascii_lowercase());
        let lit = widgets::lit_toggle_words(
            ui,
            &response,
            crate::kit::element::EDITOR_TAB.id(&tab),
            &[crate::kit::element::Checked],
            on,
            "switch",
        );
        let (fill, color) = lit.colors();
        lit.el.paint_with(painter, cell, crate::kit::element::Native { radius: 0.0, fill });
        drop(lit);
        widgets::text_in(painter, cell, Align2::CENTER_CENTER, text, theme::ui_font(theme::TEXT_SMALL), color);
    }
    picked
}

/// The ARA / Devices tabs on the left edge of `track`'s device area, in `rect` (ADR 0033 ›
/// Amendment: several ARA plug-ins on a track): two equal parts one over the other, 1 px apart,
/// ARA on top, their names turned to read upwards, the one shown (`ara`) lit. Returns the part
/// clicked (true for ARA), when it was off.
pub(super) fn ara_tabs(ui: &Ui, painter: &egui::Painter, rect: Rect, track: TrackId, ara: bool) -> Option<bool> {
    let part = (rect.height() - 1.0) / 2.0;
    let mut picked = None;
    for (index, (text, value)) in [("ARA", true), ("Devices", false)].into_iter().enumerate() {
        let cell = Rect::from_min_size(
            Pos2::new(rect.left(), rect.top() + index as f32 * (part + 1.0)),
            Vec2::new(rect.width(), part),
        );
        let response =
            widgets::button_area(ui, cell, egui::Id::unique(("ara-tab", track.0, index)), format!("{text} tab"));
        let on = value == ara;
        if response.clicked() && !on {
            picked = Some(value);
        }
        // `editor-tab` (`[checked]` for the one shown), `#tab-ara` and `#tab-chain`.
        let tab = if value { "tab-ara" } else { "tab-chain" };
        let lit = widgets::lit_toggle_kind(
            ui,
            &response,
            crate::kit::element::EDITOR_TAB.id(tab),
            &[crate::kit::element::Checked],
            on,
            "switch",
        );
        let (fill, color) = lit.colors();
        lit.el.paint_with(painter, cell, crate::kit::element::Native { radius: 0.0, fill });
        drop(lit);
        // Turned a quarter to read upwards, centered in its part: it is drawn from its baseline's
        // start, which the turn puts at the bottom left.
        let galley = painter.layout_no_wrap(text.to_string(), theme::ui_font(theme::TEXT_SMALL), color);
        let size = galley.size();
        let at = Pos2::new(cell.center().x - size.y / 2.0, cell.center().y + size.x / 2.0);
        painter.add(egui::epaint::TextShape::new(at, galley, color).with_angle(-std::f32::consts::FRAC_PI_2));
    }
    picked
}

pub(super) fn parameter_height(parameter: &GraphParameter) -> f32 {
    let themed = themed_ui(parameter);
    let parameter = &GraphParameter { ui: themed, ..parameter.clone() };
    if let Some([_, height]) = parameter.ui.size {
        return height;
    }
    let extra = if parameter.ui.label_position == LabelPosition::Top { parameter.ui.font_size + 4.0 } else { 0.0 };
    let live = parameter.modulation.is_some_and(|m| m.effective.is_finite()) && parameter.ui.show_value;
    extra
        + if parameter.ui.show_value && parameter.ui.label_position == LabelPosition::Top {
            parameter.ui.font_size + 4.0 + if live { parameter.ui.font_size + 8.0 } else { 0.0 }
        } else if live {
            16.0
        } else {
            0.0
        }
        + match parameter.control {
            ParameterControl::VerticalSlider => 80.0,
            ParameterControl::Knob | ParameterControl::LogKnob => 36.0,
            ParameterControl::Radio => parameter.ui.options.len().max(1) as f32 * (parameter.ui.font_size + 16.0),
            _ => 24.0,
        }
}

/// Where each shown parameter's cell goes: at its own position, or under the one before in a
/// column `width` wide. A cell that would end below `max_height` starts a new column to the
/// right, so a long list widens the panel instead of scrolling (ADR 0021 › Amendment: device
/// panels, 5); `f32::INFINITY` keeps one column. The theme may divide a column into cells side by
/// side, each as tall as it says (`--suhina-param-columns`, `--suhina-param-row`).
pub(super) fn parameter_layout(
    parameters: &[GraphParameter],
    width: f32,
    max_height: f32,
    hidden: &[String],
) -> Vec<Rect> {
    let (slots, row) = crate::kit::style_class::theme_param_grid();
    let cell = width / slots as f32;
    let shown = || parameters.iter().filter(|p| !hidden.contains(&p.id) && !p.is_readout());
    let placed_size = |p: &GraphParameter| p.ui.size.unwrap_or([width, parameter_height(p)]);
    // A placed cell pushes down the columns it reaches into, wherever it is in the list.
    let placed: Vec<Rect> = shown()
        .filter_map(|p| p.ui.position.map(|[x, y]| Rect::from_min_size(Pos2::new(x, y), placed_size(p).into())))
        .collect();
    let floor = |column: f32| {
        placed.iter().filter(|r| r.right() > column && r.left() < column + width).fold(0.0f32, |b, r| b.max(r.bottom()))
    };
    let (mut column, mut right, mut bottom) = (0.0f32, 0.0f32, floor(0.0));
    let (mut slot, mut line_top) = (0usize, 0.0f32);
    shown()
        .map(|parameter| {
            if let Some([x, y]) = parameter.ui.position {
                return Rect::from_min_size(Pos2::new(x, y), placed_size(parameter).into());
            }
            let height = row.map_or_else(|| parameter_height(parameter), |row| row.max(parameter_height(parameter)));
            let [w, h] = parameter.ui.size.unwrap_or([cell, height]);
            if slot == 0 {
                line_top = bottom;
                // Half a point of slack: heights summed in another order must not open a column.
                // Past every placed cell the floor is zero, so this ends. A cell wider than its
                // column keeps the next one clear of it.
                while line_top > 0.0 && line_top + h > max_height + 0.5 {
                    column = right.max(column + width);
                    right = column;
                    bottom = floor(column);
                    line_top = bottom;
                }
            }
            let rect = Rect::from_min_size(Pos2::new(column + cell * slot as f32, line_top), Vec2::new(w, h));
            bottom = bottom.max(rect.bottom());
            right = right.max(rect.right());
            slot = (slot + 1) % slots;
            rect
        })
        .collect()
}

/// Which column of `width` a cell starting at `left` is in.
fn column_of(left: f32, width: f32) -> f32 {
    (left / width.max(1.0) + 0.001).floor()
}

/// Whether `graph`'s list gets room and a line between its columns: a generated list, not one with a
/// canvas or cells it places itself, which keep their own positions.
pub(super) fn list_spreads(graph: &GraphBox) -> bool {
    graph.canvas.is_none() && graph.parameters.iter().all(|p| p.ui.position.is_none())
}

/// Moves each cell by the room before its column, a theme's cells inside a column staying together.
/// Returns where the lines between the columns go.
pub(super) fn spread_columns(cells: &mut [Rect], width: f32) -> Vec<f32> {
    let mut columns = 0.0f32;
    for cell in cells.iter_mut() {
        let column = column_of(cell.left(), width);
        columns = columns.max(column);
        *cell = cell.translate(Vec2::new(column * super::LIST_GAP, 0.0));
    }
    (1..=columns as u32).map(|k| k as f32 * width + (k as f32 - 0.5) * super::LIST_GAP).collect()
}

/// The stock controls of `graph` from the top left of the part under its nodes. With a canvas, the
/// list flows to the canvas's right and a cell the file places itself stays under the canvas, where
/// its position has always been measured from.
pub(super) fn list_cells(graph: &GraphBox, width: f32, max_height: f32) -> Vec<Rect> {
    let Some(canvas) = &graph.canvas else {
        return parameter_layout(&graph.parameters, width, max_height, &[]);
    };
    let shown = || graph.parameters.iter().filter(|p| !canvas.hidden_parameters.contains(&p.id) && !p.is_readout());
    let mut skipped = canvas.hidden_parameters.clone();
    skipped.extend(shown().filter(|p| p.ui.position.is_some()).map(|p| p.id.clone()));
    let mut flow = parameter_layout(&graph.parameters, width, max_height, &skipped).into_iter();
    shown()
        .filter_map(|p| match p.ui.position {
            Some([x, y]) => {
                let size = p.ui.size.unwrap_or([width, parameter_height(p)]);
                Some(Rect::from_min_size(Pos2::new(x, y + canvas.size[1]), size.into()))
            }
            None => flow.next().map(|cell| cell.translate(Vec2::new(canvas.size[0], 0.0))),
        })
        .collect()
}

/// A parameter's look with the theme's label position (`--suhina-param-label`) over its own.
fn themed_ui(parameter: &GraphParameter) -> suhina_device_sdk::ParameterUi {
    let mut ui = parameter.ui.clone();
    ui.label_position = match crate::kit::style_class::theme_param_label() {
        Some("top") => LabelPosition::Top,
        Some("hidden") => LabelPosition::Hidden,
        Some(_) => LabelPosition::Left,
        None => ui.label_position,
    };
    ui
}
