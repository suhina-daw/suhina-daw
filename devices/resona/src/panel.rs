// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Resona panel: a compact strip of the essential controls and an expanded control surface
//! laid out after the reference device: a left resonator display carrying the resonance type and
//! quality menus, Decay and Material/Radius, Width and the two positions, and the four model knobs
//! below it; then the tuning column with Tune, the note readout, Fine and Spread; the LFO, Filter
//! and Output sections; and a MIDI Input strip that opens the second page of MIDI note tracking.
//!
//! Every color is a Suhina theme token (`[3, 1, k]` palette or `[3, 0, 1]` display), so the panel
//! follows the active theme and accent color. Knobs, checkboxes, buttons, sliders and menus are
//! SDK custom controls drawn with theme-aware [`Draw`] commands.

use suhina_device_sdk::builtin::Layout;
use suhina_device_sdk::ui::{
    ActiveWhen, CustomControl, DeviceUi, Draw, PAGE_ID, TextAlign, TextFormat, UiBinding, UiExpression, UiGesture,
    UiValue, Widget,
};
use suhina_dsp::lfo::{Shape, wander, wave};

use crate::{PARAMS, readout, resonator_type};

const COMPACT_WIDTH: f32 = 448.0;
const COMPACT_HEIGHT: f32 = 140.0;
const EXPANDED_WIDTH: f32 = 669.0;
const EXPANDED_HEIGHT: f32 = 217.0;

const TEXT: [u8; 4] = [3, 1, 1, 255];
const TEXT_MUTED: [u8; 4] = [3, 1, 1, 170];
const POINTER: [u8; 4] = [3, 1, 1, 200];
/// A faint lift of the theme's ink: section dividers, the note box fill and hairlines. In the
/// base themes the palette's border and control colors are equal, so a divider needs its own
/// token.
const FAINT: [u8; 4] = [3, 1, 1, 22];
const PANEL: [u8; 4] = [3, 1, 2, 255];
const CONTROL: [u8; 4] = [3, 1, 3, 255];
const ACCENT: [u8; 4] = [3, 1, 5, 255];
const DISPLAY: [u8; 4] = [3, 0, 1, 255];

const TOOLTIP: &str = "Drag vertically; Shift for precision; double click resets";
const LABEL_SIZE: f32 = 11.0;
const VALUE_SIZE: f32 = 11.0;

/// The layout of Resona's panel.
pub fn layout() -> Layout {
    Layout { ui: Some(compact()), expanded: Some(expanded()), ..Layout::default() }
}

fn hidden_parameters() -> Vec<String> {
    PARAMS.iter().map(|p| p.id.to_string()).collect()
}

fn text(x: f32, y: f32, label: &str, size: f32, color: [u8; 4], align: TextAlign) -> Draw {
    Draw::Text {
        position: [x.into(), y.into()],
        text: label.into(),
        size,
        color,
        parameter: None,
        decimals: 0,
        align,
        format: TextFormat::Number,
    }
}

#[allow(clippy::too_many_arguments)]
fn bound_text(
    x: f32,
    y: f32,
    parameter: &str,
    format: TextFormat,
    decimals: usize,
    size: f32,
    color: [u8; 4],
    align: TextAlign,
) -> Draw {
    Draw::Text {
        position: [x.into(), y.into()],
        text: String::new(),
        size,
        color,
        parameter: Some(parameter.into()),
        decimals,
        align,
        format,
    }
}

#[allow(clippy::too_many_arguments)]
fn value_draw(
    x: f32,
    y: f32,
    value: UiValue,
    prefix: &str,
    suffix: &str,
    size: f32,
    color: [u8; 4],
    align: TextAlign,
    decimals: usize,
) -> Draw {
    Draw::Value {
        position: [x.into(), y.into()],
        value,
        prefix: prefix.into(),
        suffix: suffix.into(),
        color,
        size,
        decimals,
        align,
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32, color: [u8; 4], radius: f32) -> Draw {
    Draw::Rect { rect: [x.into(), y.into(), width.into(), height.into()], color, radius }
}

fn line(from: [f32; 2], to: [f32; 2], color: [u8; 4], width: f32) -> Draw {
    Draw::Line { from: [from[0].into(), from[1].into()], to: [to[0].into(), to[1].into()], color, width }
}

fn path(points: &[[f32; 2]], color: [u8; 4], width: f32, closed: bool, fill: Option<[u8; 4]>) -> Draw {
    Draw::Path { points: points.iter().map(|p| [p[0].into(), p[1].into()]).collect(), color, width, closed, fill }
}

fn eq(parameter: &str, value: f32) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Equal { a: UiValue::parameter(parameter, false), b: value.into() }))
}

fn or(a: UiValue, b: UiValue) -> UiValue {
    a + b
}

fn and(a: UiValue, b: UiValue) -> UiValue {
    a * b
}

fn not(a: UiValue) -> UiValue {
    UiValue::from(1.0) + a * UiValue::from(-1.0)
}

fn page_is(page: u16) -> UiValue {
    eq(PAGE_ID, f32::from(page))
}

fn value_at(index: usize) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Readout { index: index as u8 }))
}

fn is_wave_type() -> UiValue {
    or(eq("type", resonator_type::PIPE as f32), eq("type", resonator_type::TUBE as f32))
}

fn is_pipe() -> UiValue {
    eq("type", resonator_type::PIPE as f32)
}

fn is_ratio_type() -> UiValue {
    or(eq("type", resonator_type::MEMBRANE as f32), eq("type", resonator_type::PLATE as f32))
}

#[allow(clippy::too_many_arguments)]
fn push(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    widget: Option<Widget>,
    gesture: UiGesture,
    x: Option<UiBinding>,
    y: Option<UiBinding>,
    tooltip: &str,
    drawing: Vec<Draw>,
) {
    ui.controls.push(CustomControl {
        widget,
        visible_when: None,
        active_when: None,
        id: id.into(),
        name: name.into(),
        tooltip: tooltip.into(),
        bounds,
        gesture,
        x,
        y,
        drawing,
    });
}

fn last_mut(ui: &mut DeviceUi) -> Option<&mut CustomControl> {
    ui.controls.last_mut()
}

fn when(mut condition: Option<UiValue>, extra: UiValue) -> Option<UiValue> {
    condition = match condition.take() {
        Some(existing) => Some(and(existing, extra)),
        None => Some(extra),
    };
    condition
}

fn visible(ui: &mut DeviceUi, condition: UiValue) {
    if let Some(control) = last_mut(ui) {
        control.visible_when = when(control.visible_when.clone(), condition);
    }
}

/// Marks the last control inactive unless `active` holds, with `reason` shown while it does not.
fn inactive(ui: &mut DeviceUi, active: UiValue, reason: &str) {
    if let Some(control) = last_mut(ui) {
        control.active_when = Some(ActiveWhen::new(active, reason));
    }
}

fn only_page(ui: &mut DeviceUi, start: usize, page: UiValue) {
    for control in ui.controls.iter_mut().skip(start) {
        control.visible_when = when(control.visible_when.clone(), page.clone());
    }
}

/// One numeric readout in the panel's typography, with a transparent bound text so a typed value
/// is read in the parameter's own display unit.
#[derive(Clone, Copy)]
enum Readout {
    Percent(usize),
    Number { decimals: usize, suffix: &'static str },
    Degrees,
    Seconds,
    Frequency(usize),
    Decibels(usize),
}

impl Readout {
    fn draws(self, x: f32, y: f32, parameter: &str, color: [u8; 4], size: f32, align: TextAlign) -> Vec<Draw> {
        match self {
            Readout::Percent(decimals) => vec![
                value_draw(
                    x,
                    y,
                    UiValue::parameter(parameter, false) * UiValue::from(100.0),
                    "",
                    " %",
                    size,
                    color,
                    align,
                    decimals,
                ),
                bound_text(x, y, parameter, TextFormat::Percent, decimals, size, [3, 1, 1, 0], align),
            ],
            Readout::Number { decimals, suffix } => vec![
                value_draw(x, y, UiValue::parameter(parameter, false), "", suffix, size, color, align, decimals),
                bound_text(x, y, parameter, TextFormat::Number, decimals, size, [3, 1, 1, 0], align),
            ],
            Readout::Degrees => vec![
                value_draw(x, y, UiValue::parameter(parameter, false), "", "°", size, color, align, 0),
                bound_text(x, y, parameter, TextFormat::Number, 0, size, [3, 1, 1, 0], align),
            ],
            Readout::Seconds => vec![bound_text(x, y, parameter, TextFormat::Seconds, 2, size, color, align)],
            Readout::Frequency(decimals) => {
                vec![bound_text(x, y, parameter, TextFormat::Frequency, decimals, size, color, align)]
            }
            Readout::Decibels(decimals) => {
                vec![bound_text(x, y, parameter, TextFormat::Decibels, decimals, size, color, align)]
            }
        }
    }
}

/// Where a custom-drawn knob places its caption, dial and value in the control's local space.
#[derive(Clone)]
struct KnobLayout {
    label: [f32; 2],
    label_align: TextAlign,
    center: [f32; 2],
    value: [f32; 2],
    value_align: TextAlign,
    radius: f32,
    fine_marker: bool,
}

impl KnobLayout {
    fn centered(w: f32, center_y: f32, value_y: f32) -> Self {
        Self {
            label: [w / 2.0, 0.0],
            label_align: TextAlign::Center,
            center: [w / 2.0, center_y],
            value: [w / 2.0, value_y],
            value_align: TextAlign::Center,
            radius: 15.0,
            fine_marker: false,
        }
    }

    fn lfo(center_y: f32, value_y: f32) -> Self {
        Self {
            label: [5.0, 0.0],
            label_align: TextAlign::Left,
            center: [21.0, center_y],
            value: [22.0, value_y],
            value_align: TextAlign::Left,
            radius: 15.0,
            fine_marker: false,
        }
    }
}

/// The arc, pointer and groove of a knob; the active arc is hidden while the knob is inactive.
fn knob_marks(center: [f32; 2], parameter: &str, logarithmic: bool, enable: UiValue, radius: f32) -> Vec<Draw> {
    let angle = UiValue::from(2.35) + UiValue::normalized(parameter, logarithmic) * UiValue::from(4.7);
    let hidden = UiValue::from(1.0) + enable * UiValue::from(-1.0);
    let cx = UiValue::from(center[0]);
    let cy = UiValue::from(center[1]);
    let arc_x = cx.clone() + hidden * UiValue::from(6000.0);
    let pointer_from = 1.5;
    let pointer_to = radius * 0.68;
    let from = [
        cx.clone() + angle.clone().cos() * UiValue::from(pointer_from),
        cy.clone() + angle.clone().sin() * UiValue::from(pointer_from),
    ];
    let to = [
        cx.clone() + angle.clone().cos() * UiValue::from(pointer_to),
        cy.clone() + angle.clone().sin() * UiValue::from(pointer_to),
    ];
    vec![
        Draw::Arc {
            center: [cx.clone(), cy.clone()],
            radius: radius.into(),
            start: 2.35.into(),
            end: 7.05.into(),
            color: DISPLAY,
            width: 2.6,
        },
        Draw::Arc {
            center: [arc_x, cy],
            radius: radius.into(),
            start: 2.35.into(),
            end: angle,
            color: ACCENT,
            width: 2.6,
        },
        Draw::Line { from, to, color: POINTER, width: 1.7 },
    ]
}

/// A custom-drawn knob with its caption, arc, pointer and value.
#[allow(clippy::too_many_arguments)]
fn add_knob(
    ui: &mut DeviceUi,
    id: &str,
    parameter: &str,
    label: &str,
    bounds: [f32; 4],
    layout: KnobLayout,
    readout: Readout,
    logarithmic: bool,
    active: Option<(UiValue, &str)>,
    tooltip: &str,
) {
    let enable = active.as_ref().map_or(UiValue::from(1.0), |(condition, _)| condition.clone());
    let mut drawing = vec![text(layout.label[0], layout.label[1], label, LABEL_SIZE, TEXT_MUTED, layout.label_align)];
    if layout.fine_marker {
        let cx = layout.center[0];
        drawing.push(path(
            &[[cx - 3.5, layout.label[1] + 14.0], [cx + 3.5, layout.label[1] + 14.0], [cx, layout.label[1] + 18.0]],
            DISPLAY,
            1.0,
            true,
            Some(DISPLAY),
        ));
    }
    drawing.extend(knob_marks(layout.center, parameter, logarithmic, enable, layout.radius));
    drawing.extend(readout.draws(layout.value[0], layout.value[1], parameter, TEXT, VALUE_SIZE, layout.value_align));
    push(
        ui,
        id,
        label,
        bounds,
        None,
        UiGesture::Drag,
        None,
        Some(UiBinding { parameter: parameter.into(), logarithmic, drag_scale: 1.0 }),
        tooltip,
        drawing,
    );
    if let Some((condition, reason)) = active {
        inactive(ui, condition, reason);
    }
}

fn add_checkbox(ui: &mut DeviceUi, id: &str, name: &str, label: &str, bounds: [f32; 4], tooltip: &str) {
    let fill = UiValue::normalized(id, false) * UiValue::from(8.0);
    let drawing = vec![
        rect(4.0, 4.0, 11.0, 11.0, PANEL, 1.5),
        rect(5.5, 5.5, 8.0, 8.0, DISPLAY, 1.0),
        Draw::Rect { rect: [5.5.into(), 5.5.into(), fill, 8.0.into()], color: ACCENT, radius: 1.0 },
        text(20.0, 3.0, label, LABEL_SIZE, TEXT_MUTED, TextAlign::Left),
    ];
    push(ui, id, name, bounds, None, UiGesture::Toggle, Some(UiBinding::new(id)), None, tooltip, drawing);
}

/// A small two-state button (Hz / Sync, and the LFO stereo-mode buttons) with the accent fill
/// showing the selected state.
fn button_box(w: f32, h: f32, active: &UiValue) -> Vec<Draw> {
    let fill = active.clone() * UiValue::from((w - 2.0).max(0.0));
    vec![
        rect(0.0, 0.0, w, h, DISPLAY, 2.0),
        rect(1.0, 1.0, w - 2.0, h - 2.0, PANEL, 1.5),
        Draw::Rect { rect: [1.0.into(), 1.0.into(), fill, (h - 2.0).into()], color: ACCENT, radius: 1.5 },
    ]
}

fn phi_icon(center: [f32; 2], color: [u8; 4], background: [u8; 4], dx: UiValue) -> Vec<Draw> {
    let cx = UiValue::from(center[0]) + dx.clone();
    let cy = UiValue::from(center[1]);
    vec![
        Draw::Circle { center: [cx.clone(), cy.clone()], radius: 4.3.into(), color },
        Draw::Circle { center: [cx.clone(), cy.clone()], radius: 3.2.into(), color: background },
        Draw::Line {
            from: [cx.clone(), cy.clone() + UiValue::from(-5.2)],
            to: [cx, cy + UiValue::from(5.2)],
            color,
            width: 1.2,
        },
    ]
}

fn spin_icon(center: [f32; 2], color: [u8; 4], dx: UiValue) -> Vec<Draw> {
    let cx = UiValue::from(center[0]) + dx;
    let cy = UiValue::from(center[1]);
    let arc_at = |radius: f32, start: f32, end: f32| Draw::Arc {
        center: [cx.clone(), cy.clone()],
        radius: radius.into(),
        start: start.into(),
        end: end.into(),
        color,
        width: 1.3,
    };
    vec![arc_at(4.3, 0.3, 5.9), arc_at(2.3, 1.2, 5.4), Draw::Circle { center: [cx, cy], radius: 0.9.into(), color }]
}

#[allow(clippy::too_many_arguments)]
fn add_small_button(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    label: &str,
    bounds: [f32; 4],
    binding: &str,
    value: u16,
    active: UiValue,
    active_condition: Option<(UiValue, &str)>,
    tooltip: &str,
) {
    let [w, h] = [bounds[2], bounds[3]];
    let hide_inactive = (UiValue::from(1.0) + active.clone() * UiValue::from(-1.0)) * UiValue::from(6000.0);
    let hide_active = active.clone() * UiValue::from(6000.0);
    let label_y = ((h - 11.0) / 2.0).max(0.0);
    let mut drawing = button_box(w, h, &active);
    drawing.push(Draw::Text {
        position: [UiValue::from(w / 2.0) + hide_active, label_y.into()],
        text: label.into(),
        size: 8.5,
        color: TEXT_MUTED,
        parameter: None,
        decimals: 0,
        align: TextAlign::Center,
        format: TextFormat::Number,
    });
    drawing.push(Draw::Text {
        position: [UiValue::from(w / 2.0) + hide_inactive, label_y.into()],
        text: label.into(),
        size: 8.5,
        color: PANEL,
        parameter: None,
        decimals: 0,
        align: TextAlign::Center,
        format: TextFormat::Number,
    });
    push(ui, id, name, bounds, None, UiGesture::Set(value), Some(UiBinding::new(binding)), None, tooltip, drawing);
    if let Some((condition, reason)) = active_condition {
        inactive(ui, condition, reason);
    }
}

#[allow(clippy::too_many_arguments)]
fn add_mode_button(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    binding: &str,
    value: u16,
    active: UiValue,
    spin: bool,
    active_condition: Option<(UiValue, &str)>,
    tooltip: &str,
) {
    let [w, h] = [bounds[2], bounds[3]];
    let center = [w / 2.0, h / 2.0];
    let hide_inactive = (UiValue::from(1.0) + active.clone() * UiValue::from(-1.0)) * UiValue::from(6000.0);
    let hide_active = active.clone() * UiValue::from(6000.0);
    let mut drawing = button_box(w, h, &active);
    if spin {
        drawing.extend(spin_icon(center, PANEL, hide_inactive));
        drawing.extend(spin_icon(center, TEXT_MUTED, hide_active));
    } else {
        drawing.extend(phi_icon(center, PANEL, ACCENT, hide_inactive));
        drawing.extend(phi_icon(center, TEXT_MUTED, DISPLAY, hide_active));
    }
    push(ui, id, name, bounds, None, UiGesture::Set(value), Some(UiBinding::new(binding)), None, tooltip, drawing);
    if let Some((condition, reason)) = active_condition {
        inactive(ui, condition, reason);
    }
}

/// A menu drawn as accent-colored text and a filled triangle on the display, with no box.
fn add_accent_menu(ui: &mut DeviceUi, id: &str, name: &str, bounds: [f32; 4], size: f32, tooltip: &str) {
    let [w, h] = [bounds[2], bounds[3]];
    let arrow_y = h / 2.0 - 1.0;
    let drawing = vec![
        bound_text(4.0, 4.0, id, TextFormat::Choice, 0, size, ACCENT, TextAlign::Left),
        path(&[[w - 13.0, arrow_y], [w - 5.0, arrow_y], [w - 9.0, arrow_y + 5.0]], ACCENT, 1.0, true, Some(ACCENT)),
    ];
    push(ui, id, name, bounds, None, UiGesture::Menu, Some(UiBinding::new(id)), None, tooltip, drawing);
}

/// The LFO shape menu: a waveform icon and arrow in a dark-outlined box under its caption.
fn add_shape_menu(ui: &mut DeviceUi, bounds: [f32; 4], active_condition: Option<(UiValue, &str)>) {
    let mut drawing = vec![
        text(5.0, 0.0, "Shape", LABEL_SIZE, TEXT_MUTED, TextAlign::Left),
        rect(5.0, 22.0, 40.0, 17.0, DISPLAY, 2.0),
        rect(6.0, 23.0, 38.0, 15.0, CONTROL, 1.5),
    ];
    // Each shape's icon stays in the box only while selected; the others move out of its clip.
    for shape in 0..7usize {
        let active = eq("lfoShape", shape as f32);
        let shift = (UiValue::from(1.0) + active * UiValue::from(-1.0)) * UiValue::from(6000.0);
        let mut points = Vec::new();
        for i in 0..=24 {
            let t = i as f32 / 24.0;
            let cycles = f64::from(t);
            let value = match shape {
                0 => wave(Shape::Sine, cycles),
                1 => wave(Shape::Square, cycles),
                2 => wave(Shape::Triangle, cycles),
                3 => wave(Shape::SawUp, cycles),
                4 => wave(Shape::SawDown, cycles),
                5 => wave(Shape::Random, cycles * 3.0),
                _ => wander(cycles),
            } as f32;
            let x = UiValue::from(11.0 + t * 18.0) + shift.clone();
            let y = UiValue::from(30.5 - value * 2.7);
            points.push([x, y]);
        }
        drawing.push(Draw::Path { points, color: ACCENT, width: 1.3, closed: false, fill: None });
    }
    drawing.push(path(&[[34.0, 28.5], [42.0, 28.5], [38.0, 33.0]], ACCENT, 1.0, true, Some(ACCENT)));
    push(
        ui,
        "lfoShape",
        "LFO Shape",
        bounds,
        None,
        UiGesture::Menu,
        Some(UiBinding::new("lfoShape")),
        None,
        "LFO waveform",
        drawing,
    );
    if let Some((condition, reason)) = active_condition {
        inactive(ui, condition, reason);
    }
}

/// A dark-outlined box in the panel's control color, holding `content`.
fn drawing_box(x: f32, y: f32, w: f32, h: f32, content: Draw) -> Vec<Draw> {
    vec![rect(x, y, w, h, DISPLAY, 2.0), rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, CONTROL, 1.5), content]
}

/// A boxed choice menu with an optional caption above it.
fn add_boxed_menu(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    label: Option<&str>,
    bounds: [f32; 4],
    tooltip: &str,
    active_condition: Option<(UiValue, &str)>,
) {
    let [w, _] = [bounds[2], bounds[3]];
    let box_y = if label.is_some() { 20.0 } else { 0.0 };
    let box_h = 18.0;
    let mut drawing = Vec::new();
    if let Some(label) = label {
        drawing.push(text(5.0, 2.0, label, LABEL_SIZE, TEXT_MUTED, TextAlign::Left));
    }
    let box_x = if label.is_some() { 4.0 } else { 0.0 };
    let box_w = if label.is_some() { w - 8.0 } else { w };
    drawing.extend(drawing_box(
        box_x,
        box_y,
        box_w,
        box_h,
        bound_text(box_x + 5.0, box_y + 3.0, id, TextFormat::Choice, 0, LABEL_SIZE, ACCENT, TextAlign::Left),
    ));
    let arrow_x = box_x + box_w;
    let arrow_y = box_y + box_h / 2.0 - 1.0;
    drawing.push(path(
        &[[arrow_x - 12.0, arrow_y], [arrow_x - 6.0, arrow_y], [arrow_x - 9.0, arrow_y + 4.0]],
        ACCENT,
        1.0,
        true,
        Some(ACCENT),
    ));
    push(ui, id, name, bounds, None, UiGesture::Menu, Some(UiBinding::new(id)), None, tooltip, drawing);
    if let Some((condition, reason)) = active_condition {
        inactive(ui, condition, reason);
    }
}

/// A value that reads as caption and accent number, dragged sideways (Width, Pos. L and Pos. R).
#[allow(clippy::too_many_arguments)]
fn add_text_slider(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    label_y: f32,
    value_y: f32,
    decimals: usize,
    tooltip: &str,
) {
    let cx = bounds[2] / 2.0;
    let mut drawing = vec![text(cx, label_y, name, LABEL_SIZE, TEXT_MUTED, TextAlign::Center)];
    drawing.extend(Readout::Percent(decimals).draws(cx, value_y, id, ACCENT, VALUE_SIZE, TextAlign::Center));
    push(ui, id, name, bounds, None, UiGesture::Slide, Some(UiBinding::new(id)), None, tooltip, drawing);
}

#[allow(clippy::too_many_arguments)]
fn add_dial(
    ui: &mut DeviceUi,
    id: &str,
    label: &str,
    bounds: [f32; 4],
    decimals: usize,
    format: TextFormat,
    logarithmic: bool,
) {
    push(
        ui,
        id,
        label,
        bounds,
        Some(Widget::Dial { label: label.into(), decimals, format, image: None, readout: None }),
        UiGesture::Drag,
        None,
        Some(UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 }),
        TOOLTIP,
        Vec::new(),
    );
}

fn add_menu(ui: &mut DeviceUi, id: &str, name: &str, bounds: [f32; 4], tooltip: &str) {
    push(
        ui,
        id,
        name,
        bounds,
        Some(Widget::Menu),
        UiGesture::Menu,
        Some(UiBinding::new(id)),
        None,
        tooltip,
        Vec::new(),
    );
}

fn add_set_button(
    ui: &mut DeviceUi,
    id: &str,
    label: &str,
    bounds: [f32; 4],
    parameter: &str,
    value: u16,
    tooltip: &str,
) {
    push(
        ui,
        id,
        label,
        bounds,
        Some(Widget::Button { label: label.into(), off_label: None, indicator: false }),
        UiGesture::Set(value),
        Some(UiBinding::new(parameter)),
        None,
        tooltip,
        Vec::new(),
    );
}

fn add_graphic(ui: &mut DeviceUi, id: &str, name: &str, bounds: [f32; 4], drawing: Vec<Draw>) {
    push(ui, id, name, bounds, Some(Widget::Graphic { drawing }), UiGesture::Drag, None, None, name, Vec::new());
}

fn compact() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [COMPACT_WIDTH, COMPACT_HEIGHT],
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };
    add_graphic(
        &mut ui,
        "compact_background",
        "Background",
        [0.0, 0.0, COMPACT_WIDTH, COMPACT_HEIGHT],
        vec![rect(2.0, 2.0, 444.0, 136.0, CONTROL, 4.0), rect(4.0, 26.0, 440.0, 110.0, PANEL, 3.0)],
    );
    add_menu(&mut ui, "type", "Resonance Type", [8.0, 4.0, 112.0, 20.0], "The physical model");
    add_menu(&mut ui, "quality", "Resonator Quality", [124.0, 4.0, 86.0, 20.0], "How many modes are calculated");
    let dials: [(&str, &str, usize, usize, TextFormat, bool); 6] = [
        ("tune", "Tune", 0, 2, TextFormat::Frequency, true),
        ("decay", "Decay", 1, 2, TextFormat::Seconds, true),
        ("mix", "Dry/Wet", 3, 0, TextFormat::Percent, false),
        ("width", "Width", 4, 0, TextFormat::Percent, false),
        ("gain", "Gain", 5, 1, TextFormat::Decibels, false),
        ("spread", "Spread", 6, 0, TextFormat::Percent, false),
    ];
    for (id, label, column, decimals, format, logarithmic) in dials {
        let x = column as f32 * 64.0;
        add_dial(&mut ui, id, label, [x, 26.0, 64.0, 110.0], decimals, format, logarithmic);
    }
    add_dial(&mut ui, "material", "Material", [128.0, 26.0, 64.0, 110.0], 1, TextFormat::Percent, false);
    visible(&mut ui, not(is_wave_type()));
    add_dial(&mut ui, "radius", "Radius", [128.0, 26.0, 64.0, 110.0], 0, TextFormat::Percent, false);
    visible(&mut ui, is_wave_type());
    ui
}

fn expanded() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [EXPANDED_WIDTH, EXPANDED_HEIGHT],
        background: CONTROL,
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };
    build_main_page(&mut ui);
    let midi_start = ui.controls.len();
    build_midi_page(&mut ui);
    let page1 = page_is(1);
    only_page(&mut ui, midi_start, page1);
    ui
}

/// The isometric resonator illustration in the display, drawn in the theme's colors.
fn resonator_illustration() -> Vec<Draw> {
    let outline = [3, 1, 1, 130];
    let top_fill = [3, 1, 5, 22];
    let side_fill = [3, 1, 4, 34];
    let o = [110.0, 73.0];
    let long = [43.0, -26.0];
    let wide = [12.0, 7.0];
    let tall = [0.0, 18.0];
    let add = |a: [f32; 2], b: [f32; 2]| [a[0] + b[0], a[1] + b[1]];
    let p_long = add(o, long);
    let p_wide = add(o, wide);
    let p_both = add(p_long, wide);
    let p_down = add(o, tall);
    let p_wide_down = add(p_wide, tall);
    let p_both_down = add(p_both, tall);
    vec![
        path(&[o, p_long, p_both, p_wide], outline, 1.2, true, Some(top_fill)),
        path(&[o, p_wide, p_wide_down, p_down], outline, 1.2, true, Some(side_fill)),
        path(&[p_wide, p_both, p_both_down, p_wide_down], outline, 1.2, true, Some(side_fill)),
        line(o, p_wide, outline, 1.0),
        line(p_wide, p_wide_down, outline, 1.0),
    ]
}

/// The moving position marker in the resonator illustration. Higher parameter values sit higher
/// in the picture, matching an upward drag of the Position pad.
fn marker_drawing(vertical: &str) -> Vec<Draw> {
    let x = UiValue::from(83.0) + UiValue::normalized("decay", true) * UiValue::from(50.0);
    let y = UiValue::from(89.0) + UiValue::normalized(vertical, false) * UiValue::from(-36.0);
    vec![
        Draw::Circle { center: [x.clone(), y.clone()], radius: 8.6.into(), color: ACCENT },
        Draw::Circle { center: [x, y], radius: 6.4.into(), color: PANEL },
    ]
}

fn build_main_page(ui: &mut DeviceUi) {
    let page0 = page_is(0);
    let start = ui.controls.len();

    // --- Flush control-surface background, flat sections and dividers -------------------------
    ui.layers.extend([
        rect(0.0, 0.0, EXPANDED_WIDTH, EXPANDED_HEIGHT, CONTROL, 0.0),
        rect(30.0, 0.0, 284.0, 145.0, PANEL, 0.0),
        rect(28.0, 0.0, 2.0, EXPANDED_HEIGHT, FAINT, 0.0),
        rect(399.0, 0.0, 2.0, EXPANDED_HEIGHT, FAINT, 0.0),
        rect(517.0, 0.0, 2.0, EXPANDED_HEIGHT, FAINT, 0.0),
        rect(592.0, 0.0, 2.0, EXPANDED_HEIGHT, FAINT, 0.0),
        rect(666.0, 0.0, 2.0, EXPANDED_HEIGHT, FAINT, 0.0),
        rect(0.0, 214.0, EXPANDED_WIDTH, 2.0, FAINT, 0.0),
    ]);
    ui.layers.extend(resonator_illustration());

    // --- MIDI Input strip ---------------------------------------------------------------------
    let mut letter_y = 113.0;
    for letter in "MIDI Input".chars() {
        if letter != ' ' {
            ui.layers.push(text(16.0, letter_y, &letter.to_string(), 8.0, TEXT_MUTED, TextAlign::Center));
        }
        letter_y += 7.8;
    }
    ui.layers.push(Draw::Circle { center: [16.0.into(), 202.0.into()], radius: 4.5.into(), color: DISPLAY });

    // --- Display readouts, moving marker and the two X-Y displays ----------------------------
    let decay_and = |ui: &mut DeviceUi, vertical: &str, label: &str| {
        let mut drawing = vec![
            text(6.0, 122.0, "Decay", LABEL_SIZE, TEXT_MUTED, TextAlign::Left),
            text(102.0, 122.0, label, LABEL_SIZE, TEXT_MUTED, TextAlign::Left),
        ];
        drawing.extend(Readout::Seconds.draws(49.0, 122.0, "decay", ACCENT, LABEL_SIZE, TextAlign::Left));
        drawing.extend(Readout::Percent(1).draws(159.0, 122.0, vertical, ACCENT, LABEL_SIZE, TextAlign::Left));
        add_graphic(
            ui,
            &format!("display_readout_{vertical}"),
            &format!("{label} readout"),
            [30.0, 0.0, 284.0, 145.0],
            drawing,
        );
    };
    decay_and(ui, "material", "Material");
    visible(ui, not(is_wave_type()));
    decay_and(ui, "radius", "Radius");
    visible(ui, is_wave_type());

    add_graphic(
        ui,
        "display_dot_material",
        "Resonator position",
        [30.0, 0.0, 284.0, 145.0],
        marker_drawing("material"),
    );
    visible(ui, not(is_wave_type()));
    add_graphic(ui, "display_dot_radius", "Resonator position", [30.0, 0.0, 284.0, 145.0], marker_drawing("radius"));
    visible(ui, is_wave_type());

    // --- Resonance type, quality, Width and the two positions on the display -----------------
    add_accent_menu(
        ui,
        "type",
        "Resonance Type",
        [34.0, 0.0, 134.0, 24.0],
        11.5,
        "The physical model: Beam, Marimba, String, Membrane, Plate, Pipe or Tube",
    );
    add_accent_menu(
        ui,
        "quality",
        "Resonator Quality",
        [176.0, 0.0, 62.0, 24.0],
        11.5,
        "How many modes are calculated (Eco, Low, Med, High)",
    );
    add_text_slider(
        ui,
        "width",
        "Width",
        [248.0, 2.0, 62.0, 38.0],
        2.0,
        20.0,
        0,
        "Stereo width of the two resonators: 0 % mono, 100 % each side on its own",
    );
    add_text_slider(
        ui,
        "posL",
        "Pos. L",
        [248.0, 54.0, 62.0, 36.0],
        2.0,
        19.0,
        0,
        "Where the left resonator is heard: 0 % center, 100 % edge",
    );
    inactive(ui, not(is_wave_type()), "Always at the middle of the open end");
    add_text_slider(
        ui,
        "posR",
        "Pos. R",
        [248.0, 104.0, 62.0, 36.0],
        2.0,
        20.0,
        0,
        "Where the right resonator is heard: 0 % center, 100 % edge",
    );
    inactive(ui, not(is_wave_type()), "Always at the middle of the open end");

    // Invisible pads over the illustration bind the two X-Y axes.
    let add_xy_pad = |ui: &mut DeviceUi, id: &str, name: &str, vertical: &str| {
        push(
            ui,
            id,
            name,
            [106.0, 50.0, 66.0, 40.0],
            None,
            UiGesture::Position,
            Some(UiBinding { parameter: "decay".into(), logarithmic: true, drag_scale: 1.0 }),
            Some(UiBinding { parameter: vertical.into(), logarithmic: false, drag_scale: 1.0 }),
            "Drag the display: sideways changes Decay, up and down changes Material or Radius. Double click resets the axis under the pointer.",
            Vec::new(),
        );
    };
    add_xy_pad(ui, "xy_material", "Decay and Material", "material");
    visible(ui, not(is_wave_type()));
    add_xy_pad(ui, "xy_radius", "Decay and Radius", "radius");
    visible(ui, is_wave_type());

    // --- Four model knobs below the display ---------------------------------------------------
    let model_knob = |ui: &mut DeviceUi, id: &str, label: &str, bounds: [f32; 4], readout: Readout| {
        add_knob(
            ui,
            id,
            id,
            label,
            bounds,
            KnobLayout::centered(bounds[2], 33.5, 46.0),
            readout,
            false,
            Some((not(is_wave_type()), "Not used by Pipe or Tube")),
            TOOLTIP,
        );
    };
    model_knob(ui, "brightness", "Bright", [31.0, 147.0, 70.0, 65.0], Readout::Percent(1));
    model_knob(ui, "inharmonics", "Inharm", [102.0, 147.0, 70.0, 65.0], Readout::Percent(1));
    add_knob(
        ui,
        "ratio",
        "ratio",
        "Ratio",
        [173.0, 147.0, 70.0, 65.0],
        KnobLayout::centered(70.0, 33.5, 46.0),
        Readout::Percent(0),
        false,
        Some((is_ratio_type(), "Only used by Membrane and Plate")),
        TOOLTIP,
    );
    visible(ui, not(is_pipe()));
    add_knob(
        ui,
        "opening",
        "opening",
        "Opening",
        [173.0, 147.0, 70.0, 65.0],
        KnobLayout::centered(70.0, 33.5, 46.0),
        Readout::Percent(0),
        false,
        None,
        "How much the pipe's far end is open: closed at 0 %, open at 100 %",
    );
    visible(ui, is_pipe());
    model_knob(ui, "hit", "Hit", [244.0, 147.0, 70.0, 65.0], Readout::Percent(0));

    // --- Tuning column ------------------------------------------------------------------------
    add_knob(
        ui,
        "tune",
        "tune",
        "Tune",
        [314.0, 2.0, 85.0, 65.0],
        KnobLayout::centered(85.0, 33.5, 46.0),
        Readout::Number { decimals: 2, suffix: "" },
        true,
        None,
        "Tuning of the resonator in Hz; drag vertically, Shift for precision",
    );
    let note_readout = format!("#r{}", readout::NOTE);
    let live_readout = format!("#r{}", readout::LIVE);
    add_graphic(
        ui,
        "note_readout",
        "Note readout",
        [318.0, 70.0, 76.0, 19.0],
        vec![
            rect(0.0, 0.0, 76.0, 19.0, FAINT, 4.0),
            bound_text(10.0, 3.0, &note_readout, TextFormat::Key, 0, 11.0, DISPLAY, TextAlign::Left),
            value_draw(57.0, 3.0, value_at(readout::CENTS), "", " ct", 11.0, DISPLAY, TextAlign::Center, 0),
        ],
    );
    add_graphic(
        ui,
        "note_readout_fallback",
        "Default note",
        [318.0, 70.0, 76.0, 19.0],
        vec![text(10.0, 3.0, "C3", 11.0, DISPLAY, TextAlign::Left)],
    );
    // Before the host publishes live readouts, show the default note; a real key 0 keeps its
    // readout because LIVE is then 1.
    visible(ui, eq(&live_readout, 0.0));
    let mut fine_layout = KnobLayout::centered(85.0, 36.0, 54.0);
    fine_layout.fine_marker = true;
    add_knob(
        ui,
        "fine",
        "fine",
        "Fine",
        [314.0, 96.0, 85.0, 74.0],
        fine_layout,
        Readout::Number { decimals: 0, suffix: " ct" },
        false,
        None,
        "Fine tuning in cents; drag vertically, Shift for precision",
    );

    // Spread as a horizontal bar with the accent fill from the left.
    let spread_drawing = {
        let cx = 38.5_f32;
        let fill = UiValue::normalized("spread", false) * UiValue::from(72.0);
        let mut drawing = vec![
            text(cx, 0.0, "Spread", LABEL_SIZE, TEXT_MUTED, TextAlign::Center),
            rect(0.0, 19.0, 77.0, 19.0, FAINT, 2.0),
            rect(1.0, 20.0, 75.0, 17.0, PANEL, 1.0),
            Draw::Rect { rect: [1.0.into(), 20.0.into(), fill, 17.0.into()], color: [3, 1, 5, 130], radius: 1.0 },
        ];
        drawing.extend(Readout::Percent(1).draws(cx, 22.0, "spread", TEXT, VALUE_SIZE, TextAlign::Center));
        drawing
    };
    push(
        ui,
        "spread",
        "Spread",
        [318.0, 170.0, 77.0, 44.0],
        None,
        UiGesture::Slide,
        Some(UiBinding::new("spread")),
        None,
        "Stereo detuning of the two resonators: drag horizontally, double click resets",
        spread_drawing,
    );

    // --- LFO section --------------------------------------------------------------------------
    let lfo_active = || Some((eq("lfoOn", 1.0), "LFO is off"));
    add_checkbox(ui, "lfoOn", "LFO", "LFO", [404.0, 2.0, 80.0, 22.0], "Turns pitch modulation on or off");
    add_knob(
        ui,
        "lfoAmount",
        "lfoAmount",
        "Amount",
        [404.0, 36.0, 61.0, 54.0],
        KnobLayout::lfo(34.0, 35.0),
        Readout::Percent(1),
        false,
        lfo_active(),
        "LFO amount: at 100 % each side swings by ±1200 cents",
    );
    add_shape_menu(ui, [466.0, 35.0, 50.0, 46.0], lfo_active());
    add_knob(
        ui,
        "lfoRate",
        "lfoRate",
        "Rate",
        [404.0, 98.0, 61.0, 54.0],
        KnobLayout::lfo(34.0, 35.0),
        Readout::Number { decimals: 2, suffix: "" },
        true,
        lfo_active(),
        "Free LFO rate in Hz",
    );
    visible(ui, eq("lfoSync", 0.0));
    add_boxed_menu(
        ui,
        "lfoSyncRate",
        "LFO Sync Rate",
        Some("Rate"),
        [404.0, 98.0, 61.0, 48.0],
        "Tempo-synced cycle length in bars",
        lfo_active(),
    );
    visible(ui, eq("lfoSync", 1.0));
    add_small_button(
        ui,
        "lfoHz",
        "Rate in Hz",
        "Hz",
        [486.0, 105.0, 27.0, 18.0],
        "lfoSync",
        0,
        eq("lfoSync", 0.0),
        lfo_active(),
        "Free rate in Hz",
    );
    add_small_button(
        ui,
        "lfoSync",
        "Sync to tempo",
        "Sync",
        [486.0, 125.0, 27.0, 18.0],
        "lfoSync",
        1,
        eq("lfoSync", 1.0),
        lfo_active(),
        "Sync the LFO rate to the song tempo",
    );
    add_mode_button(
        ui,
        "lfoPhaseMode",
        "Phase mode",
        [486.0, 166.0, 27.0, 19.0],
        "lfoMode",
        0,
        eq("lfoMode", 0.0),
        false,
        lfo_active(),
        "Phase: the two LFOs share a rate, offset in phase",
    );
    add_mode_button(
        ui,
        "lfoSpinMode",
        "Spin mode",
        [486.0, 188.0, 27.0, 19.0],
        "lfoMode",
        1,
        eq("lfoMode", 1.0),
        true,
        lfo_active(),
        "Spin: the right LFO runs faster",
    );
    add_knob(
        ui,
        "lfoPhase",
        "lfoPhase",
        "Phase",
        [404.0, 160.0, 61.0, 54.0],
        KnobLayout::lfo(34.0, 35.0),
        Readout::Degrees,
        false,
        lfo_active(),
        "Phase offset of the right LFO only",
    );
    visible(ui, and(eq("lfoSync", 0.0), eq("lfoMode", 0.0)));
    add_knob(
        ui,
        "lfoSpin",
        "lfoSpin",
        "Spin",
        [404.0, 160.0, 61.0, 54.0],
        KnobLayout::lfo(34.0, 35.0),
        Readout::Percent(1),
        false,
        lfo_active(),
        "Spin: the right LFO runs faster by this amount in free mode",
    );
    visible(ui, and(eq("lfoSync", 0.0), eq("lfoMode", 1.0)));
    add_knob(
        ui,
        "lfoOffset",
        "lfoOffset",
        "Offset",
        [404.0, 160.0, 61.0, 54.0],
        KnobLayout::lfo(34.0, 35.0),
        Readout::Degrees,
        false,
        lfo_active(),
        "Offset shifts both synced LFOs",
    );
    visible(ui, eq("lfoSync", 1.0));

    // --- Filter section -----------------------------------------------------------------------
    let filter_active = || Some((eq("filterOn", 1.0), "The filter is off"));
    add_checkbox(ui, "filterOn", "Filter", "Filter", [522.0, 2.0, 68.0, 22.0], "Band-pass after the resonators");
    add_knob(
        ui,
        "filterFreq",
        "filterFreq",
        "Freq",
        [520.0, 75.0, 70.0, 65.0],
        KnobLayout::centered(70.0, 33.5, 46.0),
        Readout::Frequency(2),
        true,
        filter_active(),
        "Band-pass center frequency",
    );
    add_knob(
        ui,
        "filterWidth",
        "filterWidth",
        "Bdwidth",
        [520.0, 147.0, 70.0, 65.0],
        KnobLayout::centered(70.0, 33.5, 46.0),
        Readout::Number { decimals: 2, suffix: "" },
        false,
        filter_active(),
        "Band-pass bandwidth in octaves",
    );

    // --- Output section -----------------------------------------------------------------------
    add_knob(
        ui,
        "bleed",
        "bleed",
        "Bleed",
        [594.0, 2.0, 70.0, 65.0],
        KnobLayout::centered(70.0, 33.5, 46.0),
        Readout::Percent(1),
        false,
        Some((not(is_wave_type()), "Disabled for Pipe and Tube")),
        "Mixes the input into the resonated signal; disabled for Pipe and Tube",
    );
    add_knob(
        ui,
        "gain",
        "gain",
        "Gain",
        [594.0, 75.0, 70.0, 65.0],
        KnobLayout::centered(70.0, 33.5, 46.0),
        Readout::Decibels(1),
        false,
        None,
        "Output gain of the resonated signal",
    );
    add_graphic(
        ui,
        "limiter_led",
        "Limiter indicator",
        [646.0, 75.0, 16.0, 16.0],
        vec![
            Draw::Circle { center: [8.5.into(), 8.0.into()], radius: 4.8.into(), color: DISPLAY },
            Draw::Circle {
                center: [8.5.into(), 8.0.into()],
                radius: UiValue::Expression(Box::new(UiExpression::Min {
                    a: UiValue::from(1.0),
                    b: value_at(readout::LIMITER) * UiValue::from(0.5),
                })) * UiValue::from(4.8),
                color: ACCENT,
            },
        ],
    );
    add_knob(
        ui,
        "mix",
        "mix",
        "Dry/Wet",
        [594.0, 147.0, 70.0, 65.0],
        KnobLayout::centered(70.0, 33.5, 46.0),
        Readout::Percent(0),
        false,
        None,
        "Blend between the dry input and the resonators",
    );

    // The MIDI Input strip's arrow opens the MIDI page.
    add_set_button(
        ui,
        "page_midi",
        "v",
        [6.0, 7.0, 18.0, 18.0],
        PAGE_ID,
        1,
        "MIDI Input: open the MIDI note-tracking page",
    );
    if let Some(control) = ui.controls.last_mut() {
        control.name = "MIDI Input".into();
    }

    only_page(ui, start, page0);
}

fn build_midi_page(ui: &mut DeviceUi) {
    add_graphic(
        ui,
        "midi_background",
        "MIDI page",
        [0.0, 0.0, EXPANDED_WIDTH, EXPANDED_HEIGHT],
        vec![
            rect(0.0, 0.0, EXPANDED_WIDTH, EXPANDED_HEIGHT, CONTROL, 0.0),
            rect(14.0, 42.0, 641.0, 160.0, PANEL, 4.0),
            text(92.0, 14.0, "MIDI Input", 13.0, ACCENT, TextAlign::Left),
            text(
                34.0,
                170.0,
                "A held note sets the pitch when Frequency is on; Transpose and Fine add to it.",
                10.0,
                TEXT_MUTED,
                TextAlign::Left,
            ),
            text(
                34.0,
                186.0,
                "Last follows the newest note; Low keeps the lowest held note.",
                10.0,
                TEXT_MUTED,
                TextAlign::Left,
            ),
        ],
    );
    add_set_button(ui, "page_back", "Back", [14.0, 10.0, 66.0, 22.0], PAGE_ID, 0, "Back to the resonator controls");
    add_checkbox(
        ui,
        "midiFrequency",
        "Frequency",
        "Frequency",
        [34.0, 54.0, 170.0, 22.0],
        "The incoming MIDI note sets the tuning",
    );
    add_boxed_menu(
        ui,
        "midiMode",
        "MIDI Mode",
        Some("Mode"),
        [220.0, 50.0, 96.0, 40.0],
        "Which note wins when several are held: Last or Low",
        None,
    );
    add_knob(
        ui,
        "transpose",
        "transpose",
        "Transpose",
        [34.0, 96.0, 92.0, 65.0],
        KnobLayout::centered(92.0, 33.5, 46.0),
        Readout::Number { decimals: 0, suffix: " st" },
        false,
        None,
        "Transposes the tracked MIDI note in semitones",
    );
    add_knob(
        ui,
        "pitchBendRange",
        "pitchBendRange",
        "PB Range",
        [146.0, 96.0, 92.0, 65.0],
        KnobLayout::centered(92.0, 33.5, 46.0),
        Readout::Number { decimals: 0, suffix: " st" },
        false,
        None,
        "Pitch-bend range in semitones",
    );
    add_knob(
        ui,
        "fine_midi",
        "fine",
        "Fine",
        [258.0, 96.0, 92.0, 65.0],
        KnobLayout::centered(92.0, 33.5, 46.0),
        Readout::Number { decimals: 0, suffix: " ct" },
        false,
        None,
        "Fine tuning in cents",
    );
    add_checkbox(
        ui,
        "noteOff",
        "Note Off",
        "Note Off",
        [430.0, 54.0, 150.0, 22.0],
        "Lets MIDI Note Off mute the resonance",
    );
    add_knob(
        ui,
        "offDecay",
        "offDecay",
        "Off Decay",
        [430.0, 96.0, 92.0, 65.0],
        KnobLayout::centered(92.0, 33.5, 46.0),
        Readout::Percent(0),
        false,
        Some((eq("noteOff", 1.0), "Note Off is off")),
        "How fast a released note is damped",
    );
}

#[cfg(test)]
mod panel_tests {
    use super::*;
    use crate::INFO;

    fn drawing_colors(drawing: &[Draw], colors: &mut Vec<[u8; 4]>) {
        for draw in drawing {
            let color = match draw {
                Draw::Rect { color, .. }
                | Draw::Circle { color, .. }
                | Draw::Line { color, .. }
                | Draw::Path { color, .. }
                | Draw::Arc { color, .. }
                | Draw::Text { color, .. }
                | Draw::Value { color, .. } => *color,
                _ => continue,
            };
            colors.push(color);
        }
    }

    #[test]
    fn the_panel_loads_with_every_parameter_bound_and_inside_its_canvas() {
        let loaded = layout().panel(&INFO).expect("layout loads");
        let compact = loaded.ui.as_ref().expect("compact canvas");
        let expanded = loaded.expanded.as_ref().expect("expanded canvas");
        for canvas in [compact, expanded] {
            for control in &canvas.controls {
                let [x, y, w, h] = control.bounds;
                assert!(x >= 0.0 && y >= 0.0, "{} is outside", control.id);
                assert!(x + w <= canvas.size[0] && y + h <= canvas.size[1], "{} is outside", control.id);
            }
        }
        let bound: std::collections::HashSet<&str> = [compact, expanded]
            .into_iter()
            .flat_map(|canvas| canvas.controls.iter())
            .flat_map(|control| [control.x.as_ref(), control.y.as_ref()].into_iter().flatten())
            .map(|binding| binding.parameter.as_str())
            .filter(|id| *id != PAGE_ID)
            .collect();
        for parameter in INFO.params.iter() {
            assert!(bound.contains(&*parameter.id), "{} is not bound in the panel", parameter.id);
        }
        let ids: std::collections::HashSet<&str> =
            expanded.controls.iter().map(|control| control.id.as_str()).collect();
        assert_eq!(ids.len(), expanded.controls.len(), "control ids must be unique");
        assert_eq!(expanded.hidden_parameters.len(), INFO.params.len());
        assert!(expanded.controls.iter().any(|c| c.id == "page_midi"));
        assert!(expanded.controls.iter().any(|c| c.id == "page_back"));
    }

    #[test]
    fn the_display_marker_follows_the_position_pad_up_and_to_the_right() {
        let drawing = marker_drawing("material");
        let Draw::Circle { center, .. } = &drawing[0] else { panic!("the marker starts with its ring") };
        let evaluate = |vertical: f32, decay: f32| {
            let lookup = |id: &str, normalized: bool, _: bool| -> f64 {
                if !normalized {
                    return 0.0;
                }
                match id {
                    "decay" => f64::from(decay),
                    "material" => f64::from(vertical),
                    _ => 0.0,
                }
            };
            [center[0].evaluate(&lookup), center[1].evaluate(&lookup)]
        };
        let center = evaluate(0.5, 0.5);
        let top = evaluate(1.0, 0.5);
        let bottom = evaluate(0.0, 0.5);
        let right = evaluate(0.5, 1.0);
        assert!(
            top[1] < center[1] && center[1] < bottom[1],
            "vertical drag is inverted: {top:?} {center:?} {bottom:?}"
        );
        assert!(right[0] > center[0], "decay runs left to right: {center:?} {right:?}");
        assert!((center[0] - 108.0).abs() < 1e-3 && (center[1] - 71.0).abs() < 1e-3, "{center:?}");
    }

    #[test]
    fn the_expanded_canvas_uses_the_reference_proportions_and_theme_tokens() {
        let expanded = layout().expanded.unwrap();
        assert_eq!(expanded.size, [669.0, 217.0]);
        // Every color is a theme palette token (3,1,k) or a display token (3,0,k).
        let mut colors = Vec::new();
        drawing_colors(&expanded.layers, &mut colors);
        for control in &expanded.controls {
            drawing_colors(&control.drawing, &mut colors);
            if let Some(Widget::Graphic { drawing }) = &control.widget {
                drawing_colors(drawing, &mut colors);
            }
        }
        assert!(!colors.is_empty());
        for color in colors {
            assert!(color[0] == 3 && (color[1] == 0 || color[1] == 1), "a drawing uses a literal color {color:?}");
        }
    }
}
