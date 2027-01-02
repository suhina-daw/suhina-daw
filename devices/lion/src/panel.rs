// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Lion's panel (docs/spec/lion.md › Panel): a wide compact panel with the input, the three
//! stages on Low, Mid and High pages, feedback and the global output, and a larger editor with
//! the modulation sources and the 36 by 4 matrix. Every control is a theme-aware drawing or the
//! SDK's own tab button, so the panel follows the active theme.

use suhina_device_sdk::builtin::{COMPACT_HEIGHT, Layout};
use suhina_device_sdk::ui::{
    CustomControl, DeviceUi, Draw, PAGE_ID, PLOT_X_ID, TextAlign, TextFormat, UiBinding, UiExpression, UiGesture,
    UiValue, Widget,
};

use crate::INFO;
use crate::params::{MATRIX_SOURCES, param};

/// Compact panel width, logical pixels.
pub const WIDTH: f32 = 750.0;
/// Expanded panel height, logical pixels.
pub const EXPANDED_HEIGHT: f32 = 249.0;

const TEXT: [u8; 4] = [3, 1, 1, 255];
const TEXT_SOFT: [u8; 4] = [3, 1, 1, 172];
/// Text and icons drawn on the `--device-display` ground.
const ON_DISPLAY: [u8; 4] = [3, 0, 7, 255];
const PANEL: [u8; 4] = [3, 1, 2, 255];
const CONTROL: [u8; 4] = [3, 1, 3, 255];
const BORDER: [u8; 4] = [3, 1, 4, 255];
const DISPLAY: [u8; 4] = [3, 0, 1, 255];
const LOW: [u8; 4] = [3, 0, 2, 255];
const MID: [u8; 4] = [3, 0, 3, 255];
const HIGH: [u8; 4] = [3, 0, 4, 255];
const GOLD: [u8; 4] = [3, 0, 5, 255];
const CYAN: [u8; 4] = [3, 0, 6, 255];

/// The layout of Lion's compact and expanded panels.
pub fn layout() -> Layout {
    Layout { ui: Some(build(false)), expanded: Some(build(true)), ..Layout::default() }
}

fn alpha(color: [u8; 4], a: u8) -> [u8; 4] {
    [color[0], color[1], color[2], a]
}

fn stage_color(stage: usize) -> [u8; 4] {
    match stage {
        0 => LOW,
        1 => MID,
        _ => HIGH,
    }
}

fn source_color(source: usize) -> [u8; 4] {
    match source {
        0 => LOW,
        1 => MID,
        2 => HIGH,
        _ => GOLD,
    }
}

fn stage_id(stage: usize, suffix: &str) -> String {
    format!("stage{}{}", stage + 1, suffix)
}

fn val(value: f32) -> UiValue {
    UiValue::from(value)
}

fn param_val(id: &str) -> UiValue {
    UiValue::parameter(id, false)
}

fn norm_val(id: &str, logarithmic: bool) -> UiValue {
    UiValue::normalized(id, logarithmic)
}

fn page_is(page: u16) -> UiValue {
    param_val(PAGE_ID).equals(f32::from(page))
}

fn routing_is(value: f32) -> UiValue {
    param_val("routing").equals(value)
}

fn routing_in(values: &[f32]) -> UiValue {
    sum_terms(values.iter().map(|&value| routing_is(value)).collect())
}

/// The stage page shown, falling back to stage 1 when the routing has fewer stages than the
/// page left open or the saved page is outside the seven pages Lion defines.
fn stage_page_visible(stage: usize) -> UiValue {
    match stage {
        0 => sum_terms(vec![
            page_is(0),
            page_is(1) * routing_is(0.0),
            page_is(2) * not_expr(routing_is(3.0)),
            not_expr(sum_terms((0..=6).map(page_is).collect())),
        ]),
        1 => page_is(1) * not_expr(routing_is(0.0)),
        _ => page_is(2) * routing_is(3.0),
    }
}

fn not_expr(value: UiValue) -> UiValue {
    value * val(-1.0) + val(1.0)
}

fn min_val(a: UiValue, b: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Min { a, b }))
}

fn max_val(a: UiValue, b: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Max { a, b }))
}

fn sum_terms(mut terms: Vec<UiValue>) -> UiValue {
    if terms.is_empty() {
        return val(0.0);
    }
    while terms.len() > 1 {
        let mut next = Vec::with_capacity(terms.len().div_ceil(2));
        let mut iter = terms.into_iter();
        while let Some(a) = iter.next() {
            match iter.next() {
                Some(b) => next.push(a + b),
                None => next.push(a),
            }
        }
        terms = next;
    }
    terms.into_iter().next().unwrap_or_else(|| val(0.0))
}

fn rect(x: f32, y: f32, w: f32, h: f32, color: [u8; 4], radius: f32) -> Draw {
    Draw::Rect { rect: [val(x), val(y), val(w), val(h)], color, radius }
}

fn line(x1: f32, y1: f32, x2: f32, y2: f32, color: [u8; 4], width: f32) -> Draw {
    Draw::Line { from: [val(x1), val(y1)], to: [val(x2), val(y2)], color, width }
}

fn circle(cx: f32, cy: f32, radius: f32, color: [u8; 4]) -> Draw {
    Draw::Circle { center: [val(cx), val(cy)], radius: val(radius), color }
}

fn text(x: f32, y: f32, label: &str, size: f32, color: [u8; 4], align: TextAlign) -> Draw {
    Draw::Text {
        position: [val(x), val(y)],
        text: label.into(),
        color,
        size,
        parameter: None,
        decimals: 0,
        align,
        format: TextFormat::Number,
    }
}

fn triangle(x: f32, y: f32, w: f32, h: f32, color: [u8; 4]) -> Draw {
    Draw::Path {
        points: vec![[val(x), val(y)], [val(x + w), val(y)], [val(x + w * 0.5), val(y + h)]],
        color,
        width: 0.5,
        closed: true,
        fill: Some(color),
    }
}

#[derive(Clone)]
enum Readout {
    Percent(usize),
    Decibels,
    Frequency(usize),
    Seconds(usize),
    Choice,
    Key,
    Number { decimals: usize, suffix: &'static str },
}

impl Readout {
    #[allow(clippy::too_many_arguments)]
    fn draw(&self, id: &str, x: UiValue, y: f32, size: f32, color: [u8; 4], align: TextAlign) -> Draw {
        match self {
            Self::Percent(decimals) => Draw::Value {
                align,
                position: [x, val(y)],
                value: param_val(id) * val(100.0),
                prefix: String::new(),
                suffix: " %".into(),
                color,
                size,
                decimals: *decimals,
            },
            Self::Number { decimals, suffix } => Draw::Value {
                align,
                position: [x, val(y)],
                value: param_val(id),
                prefix: String::new(),
                suffix: (*suffix).into(),
                color,
                size,
                decimals: *decimals,
            },
            Self::Decibels => Draw::Text {
                position: [x, val(y)],
                text: String::new(),
                color,
                size,
                parameter: Some(id.into()),
                decimals: 1,
                align,
                format: TextFormat::Decibels,
            },
            Self::Frequency(decimals) => Draw::Text {
                position: [x, val(y)],
                text: String::new(),
                color,
                size,
                parameter: Some(id.into()),
                decimals: *decimals,
                align,
                format: TextFormat::Frequency,
            },
            Self::Seconds(decimals) => Draw::Text {
                position: [x, val(y)],
                text: String::new(),
                color,
                size,
                parameter: Some(id.into()),
                decimals: *decimals,
                align,
                format: TextFormat::Seconds,
            },
            Self::Choice => Draw::Text {
                position: [x, val(y)],
                text: String::new(),
                color,
                size,
                parameter: Some(id.into()),
                decimals: 0,
                align,
                format: TextFormat::Choice,
            },
            Self::Key => Draw::Text {
                position: [x, val(y)],
                text: String::new(),
                color,
                size,
                parameter: Some(id.into()),
                decimals: 0,
                align,
                format: TextFormat::Key,
            },
        }
    }
}

fn graphic_control(
    id: &str,
    name: &str,
    bounds: [f32; 4],
    drawing: Vec<Draw>,
    visible_when: Option<UiValue>,
) -> CustomControl {
    CustomControl {
        widget: Some(Widget::Graphic { drawing }),
        visible_when,
        active_when: None,
        id: id.into(),
        name: name.into(),
        tooltip: String::new(),
        bounds,
        gesture: UiGesture::Drag,
        x: None,
        y: None,
        drawing: vec![],
    }
}

#[allow(clippy::too_many_arguments)]
fn custom_control(
    id: &str,
    name: &str,
    tooltip: &str,
    bounds: [f32; 4],
    gesture: UiGesture,
    x: Option<UiBinding>,
    y: Option<UiBinding>,
    drawing: Vec<Draw>,
    visible_when: Option<UiValue>,
) -> CustomControl {
    CustomControl {
        widget: None,
        visible_when,
        active_when: None,
        id: id.into(),
        name: name.into(),
        tooltip: tooltip.into(),
        bounds,
        gesture,
        x,
        y,
        drawing,
    }
}

#[allow(clippy::too_many_arguments)]
fn page_button(
    id: &str,
    name: &str,
    label: &str,
    page: u16,
    bounds: [f32; 4],
    expand: bool,
    tooltip: &str,
    visible_when: Option<UiValue>,
) -> CustomControl {
    CustomControl {
        widget: Some(Widget::Button { label: label.into(), off_label: None, indicator: false }),
        visible_when,
        active_when: None,
        id: id.into(),
        name: name.into(),
        tooltip: tooltip.into(),
        bounds,
        gesture: if expand { UiGesture::Expand(page) } else { UiGesture::Set(page) },
        x: Some(UiBinding::new(PAGE_ID)),
        y: None,
        drawing: vec![],
    }
}

#[allow(clippy::too_many_arguments)]
fn add_knob(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    label: &str,
    bounds: [f32; 4],
    logarithmic: bool,
    color: [u8; 4],
    readout: Readout,
    max_radius: f32,
    tooltip: &str,
    visible_when: Option<UiValue>,
) {
    let [_, _, w, h] = bounds;
    let font = if h >= 68.0 { 10.0 } else { 9.0 };
    let label_h = if label.is_empty() { 0.0 } else { font + 3.0 };
    let read_h = font + 3.0;
    let avail = (h - label_h - read_h).max(0.0);
    let cx = w * 0.5;
    let cy = label_h + avail * 0.5;
    let radius = (avail * 0.5).min(w * 0.5 - 2.0).max(3.0).min(max_radius);
    let start = 2.356_194_5_f32;
    let sweep = 4.712_389_f32;
    let normalized = norm_val(id, logarithmic);
    let angle = val(start) + normalized.clone() * val(sweep);
    let end = angle.clone();
    let pointer_len = (radius - 1.2).max(0.0);
    let mut drawing = Vec::with_capacity(9);
    if !label.is_empty() {
        drawing.push(text(cx, 0.0, label, font, alpha(TEXT, 190), TextAlign::Center));
    }
    drawing.push(circle(cx, cy, radius, alpha(DISPLAY, 88)));
    drawing.push(Draw::Arc {
        center: [val(cx), val(cy)],
        radius: val(radius),
        start: val(start),
        end: val(start + sweep),
        color: alpha(BORDER, 215),
        width: 2.0,
    });
    drawing.push(Draw::Arc {
        center: [val(cx), val(cy)],
        radius: val(radius),
        start: val(start),
        end,
        color,
        width: 2.5,
    });
    let tip = [val(cx) + angle.clone().cos() * val(pointer_len), val(cy) + angle.sin() * val(pointer_len)];
    drawing.push(Draw::Line { from: [val(cx), val(cy)], to: tip, color: alpha(TEXT, 235), width: 1.6 });
    drawing.push(circle(cx, cy, 1.5, alpha(TEXT, 235)));
    let read_y = h - read_h + 1.0;
    drawing.push(readout.draw(id, val(cx), read_y, font, TEXT, TextAlign::Center));
    ui.controls.push(custom_control(
        id,
        name,
        tooltip,
        bounds,
        UiGesture::Drag,
        None,
        Some(UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 }),
        drawing,
        visible_when,
    ));
}

#[allow(clippy::too_many_arguments)]
fn add_value_field(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    readout: Readout,
    logarithmic: bool,
    color: [u8; 4],
    tooltip: &str,
    visible_when: Option<UiValue>,
) {
    let [_, _, w, h] = bounds;
    let font = if h >= 21.0 { 10.0 } else { 9.0 };
    let normalized = norm_val(id, logarithmic);
    let drawing = vec![
        rect(0.0, 0.0, w, h, alpha(BORDER, 220), 3.0),
        rect(1.0, 1.0, w - 2.0, h - 2.0, DISPLAY, 2.0),
        Draw::Rect {
            rect: [val(1.0), val(1.0), normalized * val(w - 2.0), val(h - 2.0)],
            color: alpha(color, 96),
            radius: 2.0,
        },
        readout.draw(id, val(w * 0.5), (h - font - 1.0) * 0.5, font, ON_DISPLAY, TextAlign::Center),
    ];
    ui.controls.push(custom_control(
        id,
        name,
        tooltip,
        bounds,
        UiGesture::Drag,
        None,
        Some(UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 }),
        drawing,
        visible_when,
    ));
}

#[allow(clippy::too_many_arguments)]
fn add_labeled_field(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    label: &str,
    bounds: [f32; 4],
    readout: Readout,
    logarithmic: bool,
    color: [u8; 4],
    tooltip: &str,
    visible_when: Option<UiValue>,
) {
    let [_, _, w, h] = bounds;
    let field_y = 11.0;
    let field_h = (h - field_y).max(8.0);
    let font = 9.0;
    let normalized = norm_val(id, logarithmic);
    let drawing = vec![
        text(w * 0.5, 0.0, label, 8.0, alpha(TEXT, 165), TextAlign::Center),
        rect(0.0, field_y, w, field_h, alpha(BORDER, 220), 3.0),
        rect(1.0, field_y + 1.0, w - 2.0, field_h - 2.0, DISPLAY, 2.0),
        Draw::Rect {
            rect: [val(1.0), val(field_y + 1.0), normalized * val(w - 2.0), val(field_h - 2.0)],
            color: alpha(color, 96),
            radius: 2.0,
        },
        readout.draw(id, val(w * 0.5), field_y + (field_h - font - 1.0) * 0.5, font, ON_DISPLAY, TextAlign::Center),
    ];
    ui.controls.push(custom_control(
        id,
        name,
        tooltip,
        bounds,
        UiGesture::Drag,
        None,
        Some(UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 }),
        drawing,
        visible_when,
    ));
}

#[allow(clippy::too_many_arguments)]
fn add_menu(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    color: [u8; 4],
    font: f32,
    tooltip: &str,
    visible_when: Option<UiValue>,
) {
    let [_, _, w, h] = bounds;
    let arrow = Draw::Path {
        points: vec![
            [val(w - 9.0), val(h * 0.5 - 2.0)],
            [val(w - 4.0), val(h * 0.5 - 2.0)],
            [val(w - 6.5), val(h * 0.5 + 2.0)],
        ],
        color,
        width: 0.5,
        closed: true,
        fill: Some(color),
    };
    let drawing = vec![
        rect(0.0, 0.0, w, h, alpha(BORDER, 220), 3.0),
        rect(1.0, 1.0, w - 2.0, h - 2.0, DISPLAY, 2.0),
        Readout::Choice.draw(id, val(6.0), (h - font - 1.0) * 0.5, font, color, TextAlign::Left),
        arrow,
    ];
    ui.controls.push(custom_control(
        id,
        name,
        tooltip,
        bounds,
        UiGesture::Menu,
        Some(UiBinding::new(id)),
        None,
        drawing,
        visible_when,
    ));
}

#[allow(clippy::too_many_arguments)]
fn add_toggle(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    label: &str,
    bounds: [f32; 4],
    color: [u8; 4],
    font: f32,
    tooltip: &str,
    visible_when: Option<UiValue>,
) {
    let [_, _, w, h] = bounds;
    let normalized = norm_val(id, false);
    let cx = w * 0.5;
    let label_y = (h - font - 1.0) * 0.5;
    let mut drawing = vec![
        rect(0.0, 0.0, w, h, alpha(BORDER, 220), 3.0),
        rect(1.0, 1.0, w - 2.0, h - 2.0, DISPLAY, 2.0),
        Draw::Rect {
            rect: [val(1.0), val(1.0), normalized.clone() * val(w - 2.0), val(h - 2.0)],
            color: alpha(color, 220),
            radius: 2.0,
        },
    ];
    if !label.is_empty() {
        let off_x = val(cx) + normalized.clone() * val(4096.0);
        let on_x = val(cx) + not_expr(normalized) * val(4096.0);
        drawing.push(Draw::Text {
            position: [off_x, val(label_y)],
            text: label.into(),
            color: ON_DISPLAY,
            size: font,
            parameter: None,
            decimals: 0,
            align: TextAlign::Center,
            format: TextFormat::Number,
        });
        drawing.push(Draw::Text {
            position: [on_x, val(label_y)],
            text: label.into(),
            color: DISPLAY,
            size: font,
            parameter: None,
            decimals: 0,
            align: TextAlign::Center,
            format: TextFormat::Number,
        });
    }
    ui.controls.push(custom_control(
        id,
        name,
        tooltip,
        bounds,
        UiGesture::Toggle,
        Some(UiBinding::new(id)),
        None,
        drawing,
        visible_when,
    ));
}

#[allow(clippy::too_many_arguments)]
fn add_square_toggle(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    color: [u8; 4],
    tooltip: &str,
    visible_when: Option<UiValue>,
) {
    let [_, _, w, h] = bounds;
    let normalized = norm_val(id, false);
    let drawing = vec![
        rect(0.0, 0.0, w, h, alpha(color, 190), 2.0),
        rect(2.0, 2.0, w - 4.0, h - 4.0, DISPLAY, 1.0),
        Draw::Rect { rect: [val(2.0), val(2.0), normalized * val(w - 4.0), val(h - 4.0)], color, radius: 1.0 },
    ];
    ui.controls.push(custom_control(
        id,
        name,
        tooltip,
        bounds,
        UiGesture::Toggle,
        Some(UiBinding::new(id)),
        None,
        drawing,
        visible_when,
    ));
}

fn add_power_toggle(ui: &mut DeviceUi, bounds: [f32; 4]) {
    let [_, _, w, h] = bounds;
    let normalized = norm_val("sidechainOn", false);
    let cx = w * 0.5;
    let cy = h * 0.5 + 1.0;
    let drawing = vec![
        rect(0.0, 0.0, w, h, alpha(BORDER, 220), 4.0),
        rect(1.0, 1.0, w - 2.0, h - 2.0, DISPLAY, 3.0),
        Draw::Rect {
            rect: [val(1.0), val(1.0), normalized * val(w - 2.0), val(h - 2.0)],
            color: alpha(CYAN, 85),
            radius: 3.0,
        },
        Draw::Arc {
            center: [val(cx), val(cy)],
            radius: val(4.1),
            start: val(-0.92),
            end: val(3.92),
            color: alpha(ON_DISPLAY, 225),
            width: 1.5,
        },
        line(cx, cy - 4.6, cx, cy + 0.2, alpha(ON_DISPLAY, 225), 1.5),
    ];
    ui.controls.push(custom_control(
        "sidechainOn_power",
        "External sidechain",
        "External sidechain: drive the envelope follower from the key input instead of the audio input.",
        bounds,
        UiGesture::Toggle,
        Some(UiBinding::new("sidechainOn")),
        None,
        drawing,
        None,
    ));
}

fn card(layers: &mut Vec<Draw>, [x, y, w, h]: [f32; 4]) {
    layers.push(rect(x, y, w, h, alpha(BORDER, 190), 4.0));
    layers.push(rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, CONTROL, 3.0));
}

fn route_icon(x: f32, y: f32, size: f32) -> Vec<Draw> {
    let s = size;
    let centers = [(x + s * 0.24, y + s * 0.24), (x + s * 0.5, y + s * 0.5), (x + s * 0.76, y + s * 0.76)];
    let side = (s * 0.25).max(4.0);
    let mut drawing = vec![
        line(centers[0].0, centers[0].1, centers[1].0, centers[1].1, alpha(ON_DISPLAY, 110), 1.0),
        line(centers[1].0, centers[1].1, centers[2].0, centers[2].1, alpha(ON_DISPLAY, 110), 1.0),
    ];
    for (i, (cx, cy)) in centers.into_iter().enumerate() {
        drawing.push(rect(cx - side * 0.5, cy - side * 0.5, side, side, stage_color(i), 1.0));
    }
    drawing
}

fn add_vertical_word(layers: &mut Vec<Draw>, cx: f32, start_y: f32, step: f32, word: &str, color: [u8; 4]) {
    for (i, ch) in word.chars().enumerate() {
        let label = ch.to_string();
        layers.push(text(cx, start_y + i as f32 * step, &label, 8.0, color, TextAlign::Center));
    }
}

fn rail_drawings(expanded: bool, body_top: f32) -> Vec<Draw> {
    let cx = 12.0;
    let mut drawing = vec![triangle(cx - 3.5, body_top + 3.0, 7.0, 5.0, alpha(TEXT, 150))];
    if expanded {
        add_vertical_word(&mut drawing, cx, body_top + 45.0, 9.2, "SIDECHAIN", alpha(TEXT, 155));
        drawing.push(circle(cx, body_top + 136.0, 2.0, alpha(TEXT, 95)));
    } else {
        add_vertical_word(&mut drawing, cx, body_top + 33.0, 7.4, "SIDECHAIN", alpha(TEXT, 155));
        drawing.push(circle(cx, body_top + 106.5, 1.6, alpha(TEXT, 95)));
    }
    drawing
}

fn input_decorations(expanded: bool, body_top: f32) -> Vec<Draw> {
    let mut drawing = Vec::new();
    if expanded {
        let sub = [28.0, body_top + 98.0, 152.0, 48.0];
        drawing.push(rect(sub[0], sub[1], sub[2], sub[3], DISPLAY, 3.0));
        drawing.extend(route_icon(34.0, body_top + 108.0, 26.0));
        drawing.push(text(64.0, body_top + 102.0, "Routing", 9.0, alpha(ON_DISPLAY, 190), TextAlign::Left));
        drawing.push(text(28.0, body_top + 189.0, "Blend", 8.0, alpha(TEXT, 160), TextAlign::Left));
    } else {
        let sub = [28.0, body_top + 78.0, 152.0, 34.0];
        drawing.push(rect(sub[0], sub[1], sub[2], sub[3], DISPLAY, 3.0));
        drawing.extend(route_icon(33.0, body_top + 83.0, 22.0));
        drawing.push(text(58.0, body_top + 80.0, "Routing", 8.0, alpha(ON_DISPLAY, 190), TextAlign::Left));
    }
    drawing
}

fn routing_marks(expanded: bool, body_top: f32) -> Vec<Draw> {
    let mut drawing = Vec::new();
    if expanded {
        for (i, label) in ["H", "M", "L"].into_iter().enumerate() {
            let y = body_top + 110.0 + i as f32 * 10.0;
            drawing.push(text(142.0, y, label, 8.0, alpha(ON_DISPLAY, 160), TextAlign::Left));
            drawing.push(rect(155.0, y + 1.0, 16.0, 6.0, alpha(stage_color(2 - i), 120), 1.0));
        }
        drawing.push(text(30.0, body_top + 152.0, "Low", 8.0, alpha(TEXT, 160), TextAlign::Left));
        drawing.push(text(102.0, body_top + 152.0, "High", 8.0, alpha(TEXT, 160), TextAlign::Left));
    } else {
        for (i, label) in ["H", "M", "L"].into_iter().enumerate() {
            let y = body_top + 82.0 + i as f32 * 10.0;
            drawing.push(text(142.0, y, label, 8.0, alpha(ON_DISPLAY, 160), TextAlign::Left));
            drawing.push(rect(155.0, y + 1.0, 16.0, 5.0, alpha(stage_color(2 - i), 120), 1.0));
        }
        drawing.push(text(30.0, body_top + 113.0, "Low", 8.0, alpha(TEXT, 160), TextAlign::Left));
        drawing.push(text(102.0, body_top + 113.0, "High", 8.0, alpha(TEXT, 160), TextAlign::Left));
    }
    drawing
}

fn feedback_labels(expanded: bool, body_top: f32) -> Vec<Draw> {
    let mut drawing = Vec::new();
    if expanded {
        drawing.push(text(598.0, body_top + 6.0, "FB Mode", 8.0, TEXT_SOFT, TextAlign::Left));
        drawing.push(text(598.0, body_top + 174.0, "Freq", 8.0, alpha(TEXT, 160), TextAlign::Left));
        drawing.push(text(635.0, body_top + 174.0, "Width", 8.0, alpha(TEXT, 160), TextAlign::Left));
    } else {
        drawing.push(text(598.0, body_top + 2.0, "FB Mode", 8.0, TEXT_SOFT, TextAlign::Left));
        drawing.push(text(598.0, body_top + 115.0, "Freq", 8.0, alpha(TEXT, 160), TextAlign::Left));
        drawing.push(text(635.0, body_top + 115.0, "Width", 8.0, alpha(TEXT, 160), TextAlign::Left));
    }
    drawing
}

fn global_labels(expanded: bool, body_top: f32) -> Vec<Draw> {
    let mut drawing = Vec::new();
    if expanded {
        drawing.push(text(682.0, body_top + 172.0, "Dry/Wet", 8.0, alpha(TEXT, 160), TextAlign::Left));
    } else {
        drawing.push(text(682.0, body_top + 111.0, "Dry/Wet", 8.0, alpha(TEXT, 160), TextAlign::Left));
    }
    drawing
}

fn backdrop(expanded: bool) -> Vec<Draw> {
    let body_top = if expanded { 24.0 } else { 22.0 };
    let body_h = if expanded { 223.0 } else { 144.0 };
    let mut layers = Vec::new();
    card(&mut layers, [2.0, body_top, 20.0, body_h]);
    card(&mut layers, [24.0, body_top, 160.0, body_h]);
    card(&mut layers, [186.0, body_top, 378.0, body_h]);
    card(&mut layers, [594.0, body_top, 82.0, body_h]);
    card(&mut layers, [678.0, body_top, 70.0, body_h]);
    layers.extend(rail_drawings(expanded, body_top));
    layers.extend(input_decorations(expanded, body_top));
    layers.extend(feedback_labels(expanded, body_top));
    layers.extend(global_labels(expanded, body_top));
    layers
}

type StageTabGroup = (&'static str, UiValue, &'static [(&'static str, u16)]);

fn add_stage_tabs(ui: &mut DeviceUi, expanded: bool) {
    let y = if expanded { 2.0 } else { 1.0 };
    let h = if expanded { 19.0 } else { 17.0 };
    let xs = [190.0, 312.0, 434.0];
    let groups: [StageTabGroup; 4] = [
        ("multiband", routing_is(3.0), &[("Low", 0), ("Mid", 1), ("High", 2)]),
        ("midside", routing_is(4.0), &[("Mid", 0), ("Side", 1)]),
        ("stages", routing_in(&[1.0, 2.0, 5.0, 6.0]), &[("Stage 1", 0), ("Stage 2", 1)]),
        ("single", routing_is(0.0), &[("Stage 1", 0)]),
    ];
    for (group, condition, tabs) in groups {
        for &(label, page) in tabs {
            let bounds = [xs[page as usize], y, 118.0, h];
            ui.controls.push(page_button(
                &format!("stage_tab_{group}_{}", page + 1),
                &format!("Show {label} controls"),
                label,
                page,
                bounds,
                false,
                &format!("Show the {label} controls."),
                Some(condition.clone()),
            ));
            let color = stage_color(page as usize);
            let square = [xs[page as usize] + 8.0, y + (h - 8.0) * 0.5, 8.0, 8.0];
            ui.controls.push(graphic_control(
                &format!("stage_tab_color_{group}_{}", page + 1),
                &format!("{label} stage color"),
                square,
                vec![rect(0.0, 0.0, 8.0, 8.0, color, 1.5)],
                Some(condition.clone()),
            ));
            ui.controls.push(graphic_control(
                &format!("stage_tab_mark_{group}_{}", page + 1),
                &format!("{label} stage selected"),
                [xs[page as usize], y + h - 8.0, 118.0, 8.0],
                vec![rect(0.0, 6.0, 118.0, 2.0, color, 1.0)],
                Some(condition.clone() * stage_page_visible(page as usize)),
            ));
        }
    }
}

fn add_mod_strip(ui: &mut DeviceUi, expanded: bool) {
    let body_top = if expanded { 24.0 } else { 22.0 };
    let body_h = if expanded { 223.0 } else { 144.0 };
    let bounds = [566.0, body_top, 26.0, body_h];
    ui.controls.push(page_button(
        "page_mod",
        "Modulation and matrix pages",
        "MOD",
        3,
        bounds,
        !expanded,
        if expanded {
            "Show the modulation sources and matrix pages."
        } else {
            "Open the expanded panel on the modulation and matrix pages."
        },
        None,
    ));
    let mut drawing = vec![triangle(13.0 - 3.5, 6.0, 7.0, 5.0, alpha(TEXT, 170))];
    for i in 0..3 {
        drawing.push(circle(13.0, 24.0 + i as f32 * 6.0, 1.6, alpha(TEXT, 105)));
    }
    // The button's own label is drawn in the accent's contrasting ink when selected, so the
    // decorative overlay is shown only while the strip is unselected.
    let overlay_visible = expanded.then(|| not_expr(page_is(3)));
    ui.controls.push(graphic_control(
        "page_mod_overlay",
        "Modulation strip",
        [bounds[0], bounds[1], bounds[2], body_h],
        drawing,
        overlay_visible,
    ));
}

fn add_input_controls(ui: &mut DeviceUi, expanded: bool) {
    let body_top = if expanded { 24.0 } else { 22.0 };
    if expanded {
        add_knob(
            ui,
            "drive",
            "Input drive",
            "Drive",
            [28.0, body_top + 4.0, 68.0, 82.0],
            false,
            CYAN,
            Readout::Decibels,
            21.0,
            "Input drive into the stages: pushes the shapers harder and adds its own soft limiting.",
            None,
        );
        add_knob(
            ui,
            "toneAmount",
            "Tone amount",
            "Tone",
            [98.0, body_top + 8.0, 42.0, 64.0],
            false,
            CYAN,
            Readout::Percent(1),
            13.0,
            "Tilt tone: negative darkens the input, positive brightens it.",
            None,
        );
        add_toggle(
            ui,
            "color",
            "Color compensation",
            "Color",
            [146.0, body_top + 4.0, 32.0, 18.0],
            CYAN,
            8.0,
            "Color compensation: cancels the tone section and drive tone so the stages color the sound without the input tilt.",
            None,
        );
        add_value_field(
            ui,
            "toneFrequency",
            "Tone frequency",
            [98.0, body_top + 73.0, 80.0, 20.0],
            Readout::Frequency(0),
            true,
            CYAN,
            "Corner frequency of the tilt tone.",
            None,
        );
        add_menu(
            ui,
            "routing",
            "Routing",
            [64.0, body_top + 116.0, 76.0, 20.0],
            LOW,
            9.2,
            "How the three stages are wired: single, serial, parallel, multi band, mid side, feedback or delay.",
            None,
        );
        add_value_field(
            ui,
            "lowCrossover",
            "Low / mid crossover",
            [28.0, body_top + 163.0, 70.0, 20.0],
            Readout::Frequency(0),
            true,
            LOW,
            "Split frequency between the low stage and the mid and high stages in multi-band routings.",
            Some(routing_is(3.0)),
        );
        add_value_field(
            ui,
            "highCrossover",
            "Mid / high crossover",
            [100.0, body_top + 163.0, 80.0, 20.0],
            Readout::Frequency(0),
            true,
            HIGH,
            "Split frequency between the mid and high stages in multi-band routings.",
            Some(routing_is(3.0)),
        );
        add_value_field(
            ui,
            "blend",
            "Blend",
            [28.0, body_top + 200.0, 152.0, 20.0],
            Readout::Percent(1),
            false,
            CYAN,
            "Balance between the routed stage branches in the serial, parallel, mid-side, feedback and delay routings.",
            None,
        );
    } else {
        add_knob(
            ui,
            "drive",
            "Input drive",
            "Drive",
            [28.0, body_top + 2.0, 64.0, 66.0],
            false,
            CYAN,
            Readout::Decibels,
            17.5,
            "Input drive into the stages: pushes the shapers harder and adds its own soft limiting.",
            None,
        );
        add_knob(
            ui,
            "toneAmount",
            "Tone amount",
            "Tone",
            [102.0, body_top + 6.0, 40.0, 50.0],
            false,
            CYAN,
            Readout::Percent(1),
            11.0,
            "Tilt tone: negative darkens the input, positive brightens it.",
            None,
        );
        add_toggle(
            ui,
            "color",
            "Color compensation",
            "Color",
            [146.0, body_top + 2.0, 32.0, 16.0],
            CYAN,
            8.0,
            "Color compensation: cancels the tone section and drive tone so the stages color the sound without the input tilt.",
            None,
        );
        add_value_field(
            ui,
            "toneFrequency",
            "Tone frequency",
            [98.0, body_top + 59.0, 82.0, 17.0],
            Readout::Frequency(0),
            true,
            CYAN,
            "Corner frequency of the tilt tone.",
            None,
        );
        add_menu(
            ui,
            "routing",
            "Routing",
            [58.0, body_top + 90.0, 68.0, 17.0],
            LOW,
            8.8,
            "How the three stages are wired: single, serial, parallel, multi band, mid side, feedback or delay.",
            None,
        );
        add_value_field(
            ui,
            "lowCrossover",
            "Low / mid crossover",
            [28.0, body_top + 123.0, 70.0, 18.0],
            Readout::Frequency(0),
            true,
            LOW,
            "Split frequency between the low stage and the mid and high stages in multi-band routings.",
            Some(routing_is(3.0)),
        );
        add_value_field(
            ui,
            "highCrossover",
            "Mid / high crossover",
            [100.0, body_top + 123.0, 80.0, 18.0],
            Readout::Frequency(0),
            true,
            HIGH,
            "Split frequency between the mid and high stages in multi-band routings.",
            Some(routing_is(3.0)),
        );
    }
}

fn add_feedback_controls(ui: &mut DeviceUi, expanded: bool) {
    let body_top = if expanded { 24.0 } else { 22.0 };
    let mode_condition = || {
        let mode = param_val("feedbackTimeMode");
        [mode.clone().equals(0.0), mode.clone().equals(4.0), {
            // Synced, Triplet and Dotted share the note-division field.
            sum_terms(vec![mode.clone().equals(1.0), mode.clone().equals(2.0), mode.equals(3.0)])
        }]
    };
    if expanded {
        add_menu(
            ui,
            "feedbackTimeMode",
            "Feedback time mode",
            [598.0, body_top + 18.0, 74.0, 21.0],
            ON_DISPLAY,
            9.5,
            "How the feedback delay time is set: free time, tempo synced, triplet, dotted or a tuned note.",
            None,
        );
        let conditions = mode_condition();
        add_value_field(
            ui,
            "feedbackTime",
            "Feedback time",
            [598.0, body_top + 43.0, 74.0, 22.0],
            Readout::Seconds(1),
            true,
            CYAN,
            "Feedback delay time in milliseconds.",
            Some(conditions[0].clone()),
        );
        add_menu(
            ui,
            "feedbackSynced",
            "Feedback synced rate",
            [598.0, body_top + 43.0, 74.0, 22.0],
            CYAN,
            9.5,
            "Feedback delay time as a note division.",
            Some(conditions[2].clone()),
        );
        add_value_field(
            ui,
            "feedbackNote",
            "Feedback note",
            [598.0, body_top + 43.0, 74.0, 22.0],
            Readout::Key,
            false,
            CYAN,
            "Feedback delay time tuned to a MIDI note.",
            Some(conditions[1].clone()),
        );
        add_knob(
            ui,
            "feedbackAmount",
            "Feedback amount",
            "Amount",
            [600.0, body_top + 69.0, 70.0, 76.0],
            false,
            CYAN,
            Readout::Percent(1),
            17.0,
            "How much of the feedback loop's delayed, band-limited signal returns to the input.",
            None,
        );
        add_toggle(
            ui,
            "feedbackInvert",
            "Feedback invert",
            "Inv",
            [598.0, body_top + 150.0, 35.0, 18.0],
            CYAN,
            8.5,
            "Invert the feedback signal's polarity.",
            None,
        );
        add_toggle(
            ui,
            "feedbackGate",
            "Feedback gate",
            "Gate",
            [635.0, body_top + 150.0, 37.0, 18.0],
            CYAN,
            8.5,
            "Gate the feedback loop with the input, so it decays instead of circulating forever.",
            None,
        );
        add_value_field(
            ui,
            "feedbackFrequency",
            "Feedback frequency",
            [598.0, body_top + 186.0, 35.0, 24.0],
            Readout::Frequency(0),
            true,
            CYAN,
            "Center frequency of the feedback loop's band-pass filter.",
            None,
        );
        add_value_field(
            ui,
            "feedbackWidth",
            "Feedback width",
            [635.0, body_top + 186.0, 37.0, 24.0],
            Readout::Number { decimals: 2, suffix: "" },
            false,
            CYAN,
            "Width of the feedback loop's band-pass filter in octaves.",
            None,
        );
    } else {
        add_menu(
            ui,
            "feedbackTimeMode",
            "Feedback time mode",
            [598.0, body_top + 12.0, 74.0, 16.0],
            ON_DISPLAY,
            8.8,
            "How the feedback delay time is set: free time, tempo synced, triplet, dotted or a tuned note.",
            None,
        );
        let conditions = mode_condition();
        add_value_field(
            ui,
            "feedbackTime",
            "Feedback time",
            [598.0, body_top + 30.0, 74.0, 16.0],
            Readout::Seconds(1),
            true,
            CYAN,
            "Feedback delay time in milliseconds.",
            Some(conditions[0].clone()),
        );
        add_menu(
            ui,
            "feedbackSynced",
            "Feedback synced rate",
            [598.0, body_top + 30.0, 74.0, 16.0],
            CYAN,
            8.8,
            "Feedback delay time as a note division.",
            Some(conditions[2].clone()),
        );
        add_value_field(
            ui,
            "feedbackNote",
            "Feedback note",
            [598.0, body_top + 30.0, 74.0, 16.0],
            Readout::Key,
            false,
            CYAN,
            "Feedback delay time tuned to a MIDI note.",
            Some(conditions[1].clone()),
        );
        add_knob(
            ui,
            "feedbackAmount",
            "Feedback amount",
            "Amount",
            [600.0, body_top + 48.0, 70.0, 50.0],
            false,
            CYAN,
            Readout::Percent(1),
            12.5,
            "How much of the feedback loop's delayed, band-limited signal returns to the input.",
            None,
        );
        add_toggle(
            ui,
            "feedbackInvert",
            "Feedback invert",
            "Inv",
            [598.0, body_top + 100.0, 35.0, 14.0],
            CYAN,
            8.0,
            "Invert the feedback signal's polarity.",
            None,
        );
        add_toggle(
            ui,
            "feedbackGate",
            "Feedback gate",
            "Gate",
            [635.0, body_top + 100.0, 37.0, 14.0],
            CYAN,
            8.0,
            "Gate the feedback loop with the input, so it decays instead of circulating forever.",
            None,
        );
        add_value_field(
            ui,
            "feedbackFrequency",
            "Feedback frequency",
            [598.0, body_top + 124.0, 35.0, 18.0],
            Readout::Frequency(0),
            true,
            CYAN,
            "Center frequency of the feedback loop's band-pass filter.",
            None,
        );
        add_value_field(
            ui,
            "feedbackWidth",
            "Feedback width",
            [635.0, body_top + 124.0, 37.0, 18.0],
            Readout::Number { decimals: 2, suffix: "" },
            false,
            CYAN,
            "Width of the feedback loop's band-pass filter in octaves.",
            None,
        );
    }
}

fn add_global_controls(ui: &mut DeviceUi, expanded: bool) {
    let body_top = if expanded { 24.0 } else { 22.0 };
    if expanded {
        add_knob(
            ui,
            "compAmount",
            "Compression amount",
            "Compress",
            [681.0, body_top + 4.0, 64.0, 72.0],
            false,
            CYAN,
            Readout::Percent(0),
            19.0,
            "Soft-knee compression after the stages, before the output gain; zero bypasses it.",
            None,
        );
        add_toggle(
            ui,
            "compHighPass",
            "Compressor sidechain high-pass",
            "SC HP",
            [684.0, body_top + 79.0, 58.0, 17.0],
            GOLD,
            8.5,
            "High-pass the compressor's detector so bass does not pump the level.",
            None,
        );
        add_knob(
            ui,
            "output",
            "Output",
            "Output",
            [681.0, body_top + 100.0, 64.0, 68.0],
            false,
            CYAN,
            Readout::Decibels,
            18.0,
            "Output gain before the hard clip.",
            None,
        );
        add_value_field(
            ui,
            "mix",
            "Dry/Wet",
            [681.0, body_top + 183.0, 62.0, 19.0],
            Readout::Percent(0),
            false,
            CYAN,
            "Balance between the processed signal and the dry input.",
            None,
        );
        add_toggle(
            ui,
            "hiQuality",
            "High quality",
            "Hi-Q",
            [684.0, body_top + 206.0, 58.0, 15.0],
            CYAN,
            8.0,
            "Run the shapers at 4x oversampling to reduce aliasing.",
            None,
        );
    } else {
        add_knob(
            ui,
            "compAmount",
            "Compression amount",
            "Compress",
            [681.0, body_top + 1.0, 64.0, 47.0],
            false,
            CYAN,
            Readout::Percent(0),
            13.0,
            "Soft-knee compression after the stages, before the output gain; zero bypasses it.",
            None,
        );
        add_toggle(
            ui,
            "compHighPass",
            "Compressor sidechain high-pass",
            "SC HP",
            [685.0, body_top + 50.0, 56.0, 14.0],
            GOLD,
            8.0,
            "High-pass the compressor's detector so bass does not pump the level.",
            None,
        );
        add_knob(
            ui,
            "output",
            "Output",
            "Output",
            [681.0, body_top + 66.0, 64.0, 43.0],
            false,
            CYAN,
            Readout::Decibels,
            12.0,
            "Output gain before the hard clip.",
            None,
        );
        add_value_field(
            ui,
            "mix",
            "Dry/Wet",
            [681.0, body_top + 122.0, 64.0, 18.0],
            Readout::Percent(0),
            false,
            CYAN,
            "Balance between the processed signal and the dry input.",
            None,
        );
    }
}

#[derive(Clone, Copy)]
struct DisplayGeom {
    screen_h: f32,
    label_y: f32,
    label_x: f32,
    label_size: f32,
    square_y: f32,
    square: f32,
    value_y: f32,
    value_h: f32,
    menu_w: f32,
    field_w: f32,
}

fn display_geom(compact: bool) -> DisplayGeom {
    if compact {
        DisplayGeom {
            screen_h: 40.0,
            label_y: 43.0,
            label_x: 18.0,
            label_size: 9.0,
            square_y: 44.0,
            square: 11.0,
            value_y: 56.0,
            value_h: 16.0,
            menu_w: 90.0,
            field_w: 76.0,
        }
    } else {
        DisplayGeom {
            screen_h: 70.0,
            label_y: 76.0,
            label_x: 20.0,
            label_size: 10.0,
            square_y: 77.0,
            square: 12.0,
            value_y: 92.0,
            value_h: 24.0,
            menu_w: 96.0,
            field_w: 78.0,
        }
    }
}

fn shaper_curve_y(stage: usize, shaper_type: usize, pad_y: f32, plot_h: f32) -> UiValue {
    let amount = norm_val(&stage_id(stage, "ShaperAmount"), false);
    let bias = param_val(&stage_id(stage, "ShaperBias"));
    let x = param_val(PLOT_X_ID);
    let x2 = x * val(2.0) + val(-1.0);
    let gain = val(1.3) + amount.clone() * val(3.7);
    let w = (x2 + bias * val(0.75)) * gain;
    let limit = val(std::f32::consts::FRAC_PI_2);
    let soft = || min_val(limit.clone(), max_val(limit.clone() * val(-1.0), w.clone())).sin();
    let curve = match shaper_type {
        // Soft Sine, and Noise Injection, which is a Soft Sine with noise added.
        0 | 10 => soft(),
        // Digital Clip: a hard flat top.
        1 => min_val(val(0.9), max_val(val(-0.9), w.clone())),
        // Bit Crusher: coarse steps across the input.
        2 => {
            let saw = wave_val(3.0, w.clone() * val(0.22)) * val(0.45);
            let square = wave_val(4.0, w * val(0.44)) * val(0.35);
            saw + square
        }
        // Diode Clipper: a smooth saturating curve.
        3 => (min_val(limit.clone(), max_val(limit.clone() * val(-1.0), w * val(0.9))).sin()) * val(0.9),
        // Tube Preamp: an asymmetric saturating curve.
        4 => {
            let shifted = min_val(limit.clone(), max_val(limit.clone() * val(-1.0), w * val(0.7) + val(-0.08)));
            shifted.sin() * val(0.9) + val(0.04)
        }
        // Half Wave Rectifier: the negative half stays on the center line.
        5 => max_val(val(0.0), soft()),
        // Full Wave Rectifier: both halves fold upward.
        6 => {
            let s = soft();
            max_val(s.clone(), s * val(-1.0))
        }
        // Polynomial: the bounded cubic.
        7 => {
            let q = min_val(val(2.0), max_val(val(-2.0), w));
            let q2 = q.clone() * q.clone();
            let q3 = q2 * q.clone();
            (q + q3 * val(-1.0 / 3.0)) * val(0.62)
        }
        // Fractal: three folded harmonics.
        8 => {
            let first = (w.clone() * val(1.2)).sin() * val(0.55);
            let second = (w.clone() * val(2.7) + val(0.7)).sin() * val(0.28);
            let third = (w * val(4.6) + val(1.9)).sin() * val(0.17);
            sum_terms(vec![first, second, third])
        }
        // Tri Fold: a triangle wavefolder.
        9 => wave_val(1.0, w * val(0.12)) * val(0.9),
        // Shards: a time-varying triangle folder.
        _ => wave_val(1.0, w * val(0.2)) * val(0.75),
    };
    let center = val(pad_y + plot_h * 0.5);
    let amplitude = val(plot_h * 0.42);
    center + curve * amplitude * val(-1.0)
}

fn wave_val(shape: f32, cycles: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Wave { shape: val(shape), cycles }))
}

fn filter_curve_y(stage: usize, filter_type: usize, pad_y: f32, plot_h: f32) -> UiValue {
    let x = param_val(PLOT_X_ID);
    let cutoff = norm_val(&stage_id(stage, "FilterFrequency"), true);
    let d = x.clone() + cutoff.clone() * val(-1.0);
    let low = (x.clone() * val(-2.2) + cutoff.clone() * val(2.2)).sin();
    let high = (x * val(2.2) + cutoff * val(-2.2)).sin();
    let bell = (d.clone() * d.clone() * val(-10.0)).exp();
    let resonance = norm_val(&stage_id(stage, "FilterResonance"), false);
    let bump = bell.clone() * resonance * val(0.9);
    let shape = match filter_type {
        // Low-pass, band-pass and high-pass show their resonance peak at the corner.
        0 => low.clone() + bump,
        1 => bell.clone() * val(1.05) + bump * val(0.5),
        2 => high.clone() + bump,
        // Notch and Peak dip and lift around the corner; Peak follows the signed gain.
        3 => bell.clone() * val(-0.95),
        4 => bell.clone() * param_val(&stage_id(stage, "FilterPeak")) * val(0.95 / 12.0),
        // Morph cycles low-pass, band-pass, high-pass and notch and back to low-pass.
        5 => {
            let morph = norm_val(&stage_id(stage, "FilterMorph"), false);
            let theta = morph * val(std::f32::consts::TAU);
            let low_weight = max_val(theta.clone().cos(), val(0.0));
            let band_weight = max_val(theta.clone().sin(), val(0.0));
            let high_phase = theta.clone() + val(std::f32::consts::PI);
            let high_weight = max_val(high_phase.clone().cos(), val(0.0));
            let notch_weight = max_val(high_phase.sin(), val(0.0));
            sum_terms(vec![
                low * low_weight,
                bell.clone() * band_weight * val(1.05),
                high * high_weight,
                bell * notch_weight * val(-0.95),
            ])
        }
        // Comb and Resampling show their ripple around the corner; Dispersion is all-pass with
        // flat magnitude.
        6 => (d.clone() * val(7.0)).sin() * val(0.55),
        7 => (d.clone() * val(12.0)).sin() * val(0.55),
        8 => val(0.0),
        _ => val(0.0),
    };
    let center = val(pad_y + plot_h * 0.5);
    center + shape * val(-plot_h * 0.44)
}

fn display_graphic(
    stage: usize,
    shaper: bool,
    kind: usize,
    bounds: [f32; 4],
    compact: bool,
    color: [u8; 4],
    visible_when: Option<UiValue>,
) -> CustomControl {
    let geom = display_geom(compact);
    let [_, _, w, _] = bounds;
    let screen_h = geom.screen_h;
    let pad_x = 6.0;
    let pad_y = 5.0;
    let plot_w = w - 2.0 * pad_x;
    let plot_h = screen_h - 2.0 * pad_y;
    let mut drawing = vec![
        rect(0.0, 0.0, w, screen_h, alpha(BORDER, 220), 3.0),
        rect(1.0, 1.0, w - 2.0, screen_h - 2.0, DISPLAY, 2.0),
    ];
    for i in 1..4 {
        let x = pad_x + plot_w * i as f32 / 4.0;
        drawing.push(line(x, pad_y, x, screen_h - pad_y, alpha(BORDER, 65), 1.0));
    }
    for j in 1..2 {
        let y = pad_y + plot_h * j as f32 / 2.0;
        drawing.push(line(pad_x, y, w - pad_x, y, alpha(BORDER, 65), 1.0));
    }
    if shaper {
        drawing.push(line(w * 0.5, pad_y, w * 0.5, screen_h - pad_y, alpha(BORDER, 125), 1.0));
        drawing.push(Draw::Plot {
            from: val(pad_x),
            to: val(w - pad_x),
            top: val(pad_y),
            bottom: val(screen_h - pad_y),
            samples: 48,
            y: shaper_curve_y(stage, kind, pad_y, plot_h),
            color,
            width: 2.2,
        });
    } else {
        let cutoff = norm_val(&stage_id(stage, "FilterFrequency"), true);
        let marker_x = val(pad_x) + cutoff * val(plot_w);
        drawing.push(Draw::Line {
            from: [marker_x.clone(), val(pad_y)],
            to: [marker_x, val(screen_h - pad_y)],
            color: alpha(color, 105),
            width: 1.0,
        });
        drawing.push(Draw::Plot {
            from: val(pad_x),
            to: val(w - pad_x),
            top: val(pad_y),
            bottom: val(screen_h - pad_y),
            samples: 64,
            y: filter_curve_y(stage, kind, pad_y, plot_h),
            color,
            width: 2.2,
        });
    }
    let title = if shaper { "Shaper" } else { "Filter" };
    let right = if shaper { "Level" } else { "Res." };
    drawing.push(text(geom.label_x, geom.label_y, title, geom.label_size, alpha(TEXT, 195), TextAlign::Left));
    drawing.push(text(
        w - 2.0 - geom.field_w * 0.5,
        geom.label_y,
        right,
        geom.label_size,
        alpha(TEXT, 170),
        TextAlign::Center,
    ));
    let (id, name) = if shaper {
        let type_name = crate::params::SHAPER_TYPE_NAMES.get(kind).copied().unwrap_or("shaper");
        (
            format!("stage{}_shaper_display_{}", stage + 1, kind),
            format!("Stage {} shaper curve ({type_name})", stage + 1),
        )
    } else {
        let type_name = crate::params::FILTER_TYPE_NAMES.get(kind).copied().unwrap_or("filter");
        (
            format!("stage{}_filter_display_{}", stage + 1, kind),
            format!("Stage {} filter curve ({type_name})", stage + 1),
        )
    };
    graphic_control(&id, &name, bounds, drawing, visible_when)
}

fn add_stage_pages(ui: &mut DeviceUi, expanded: bool) {
    let body_top = if expanded { 24.0 } else { 22.0 };
    let geom = display_geom(!expanded);
    for stage in 0..3 {
        let visible = stage_page_visible(stage);
        let color = stage_color(stage);
        let number = stage + 1;
        let (amount_bounds, bias_bounds, freq_bounds, pre_bounds, stage_bounds) = if expanded {
            (
                [198.0, body_top + 4.0, 72.0, 80.0],
                [282.0, body_top + 12.0, 58.0, 72.0],
                [354.0, body_top + 4.0, 92.0, 80.0],
                [458.0, body_top + 18.0, 44.0, 22.0],
                [510.0, body_top + 18.0, 44.0, 22.0],
            )
        } else {
            (
                [198.0, body_top + 2.0, 64.0, 64.0],
                [282.0, body_top + 6.0, 52.0, 60.0],
                [362.0, body_top + 2.0, 86.0, 64.0],
                [462.0, body_top + 14.0, 42.0, 20.0],
                [512.0, body_top + 14.0, 44.0, 20.0],
            )
        };
        add_knob(
            ui,
            &stage_id(stage, "ShaperAmount"),
            &format!("Stage {number} shaper amount"),
            "Amount",
            amount_bounds,
            false,
            color,
            Readout::Percent(1),
            if expanded { 22.0 } else { 17.5 },
            &format!("Stage {number} shaper amount: how far the shaper bends the stage signal."),
            Some(visible.clone()),
        );
        add_knob(
            ui,
            &stage_id(stage, "ShaperBias"),
            &format!("Stage {number} shaper bias"),
            "Bias",
            bias_bounds,
            false,
            color,
            Readout::Number { decimals: 2, suffix: "" },
            if expanded { 16.0 } else { 12.5 },
            &format!("Stage {number} shaper bias: shifts the shaper toward one side, adding even harmonics."),
            Some(visible.clone()),
        );
        add_knob(
            ui,
            &stage_id(stage, "FilterFrequency"),
            &format!("Stage {number} filter frequency"),
            "Frequency",
            freq_bounds,
            true,
            color,
            Readout::Frequency(0),
            if expanded { 22.0 } else { 17.5 },
            &format!("Stage {number} filter frequency: the corner or band center of the stage's filter."),
            Some(visible.clone()),
        );
        add_toggle(
            ui,
            &stage_id(stage, "FilterPre"),
            &format!("Stage {number} filter pre"),
            "Pre",
            pre_bounds,
            color,
            if expanded { 9.5 } else { 9.0 },
            &format!("Place stage {number}'s filter before its shaper instead of after it."),
            Some(visible.clone()),
        );
        add_toggle(
            ui,
            &stage_id(stage, "On"),
            &format!("Stage {number} on"),
            "Stage",
            stage_bounds,
            color,
            if expanded { 9.5 } else { 9.0 },
            &format!("Bypass or enable stage {number}."),
            Some(visible.clone()),
        );
        if expanded {
            add_labeled_field(
                ui,
                &stage_id(stage, "FilterMorph"),
                &format!("Stage {number} filter morph"),
                "Morph",
                [458.0, body_top + 48.0, 44.0, 28.0],
                Readout::Number { decimals: 2, suffix: "" },
                false,
                color,
                &format!(
                    "Stage {number} filter morph: cycles low-pass, band-pass, high-pass and notch and back to low-pass."
                ),
                Some(visible.clone()),
            );
            add_labeled_field(
                ui,
                &stage_id(stage, "FilterPeak"),
                &format!("Stage {number} filter peak gain"),
                "Peak",
                [510.0, body_top + 48.0, 44.0, 28.0],
                Readout::Number { decimals: 1, suffix: " dB" },
                false,
                color,
                &format!("Stage {number} filter peak gain, used by the Peak filter type."),
                Some(visible.clone()),
            );
        }
        let (shaper_area, filter_area) = if expanded {
            ([190.0, body_top + 92.0, 182.0, 126.0], [376.0, body_top + 92.0, 184.0, 126.0])
        } else {
            ([190.0, body_top + 69.0, 182.0, 73.0], [376.0, body_top + 69.0, 184.0, 73.0])
        };
        let shaper_type_param = param_val(&stage_id(stage, "ShaperType"));
        for shaper_type in 0..crate::params::SHAPER_TYPE_NAMES.len() {
            let shaper_visible = visible.clone() * shaper_type_param.clone().equals(shaper_type as f32);
            ui.controls.push(display_graphic(
                stage,
                true,
                shaper_type,
                shaper_area,
                !expanded,
                color,
                Some(shaper_visible),
            ));
        }
        let filter_type_param = param_val(&stage_id(stage, "FilterType"));
        for filter_type in 0..crate::params::FILTER_TYPE_NAMES.len() {
            let filter_visible = visible.clone() * filter_type_param.clone().equals(filter_type as f32);
            ui.controls.push(display_graphic(
                stage,
                false,
                filter_type,
                filter_area,
                !expanded,
                color,
                Some(filter_visible),
            ));
        }

        let square_toggle_at =
            |area: [f32; 4]| -> [f32; 4] { [area[0] + 2.0, area[1] + geom.square_y, geom.square, geom.square] };
        add_square_toggle(
            ui,
            &stage_id(stage, "ShaperOn"),
            &format!("Stage {number} shaper on"),
            square_toggle_at(shaper_area),
            color,
            &format!("Enable or bypass stage {number}'s shaper."),
            Some(visible.clone()),
        );
        add_square_toggle(
            ui,
            &stage_id(stage, "FilterOn"),
            &format!("Stage {number} filter on"),
            square_toggle_at(filter_area),
            color,
            &format!("Enable or bypass stage {number}'s filter."),
            Some(visible.clone()),
        );
        let menu_font = if expanded { 8.5 } else { 8.0 };
        let value_font_h = geom.value_h;
        add_menu(
            ui,
            &stage_id(stage, "ShaperType"),
            &format!("Stage {number} shaper type"),
            [shaper_area[0] + 2.0, shaper_area[1] + geom.value_y, geom.menu_w, value_font_h],
            color,
            menu_font,
            &format!(
                "Stage {number} shaper type: Soft Sine, Digital Clip, Bit Crusher, Diode Clipper, Tube Preamp, Half or Full Wave Rectifier, Polynomial, Fractal, Tri Fold, Noise Injection or Shards."
            ),
            Some(visible.clone()),
        );
        add_value_field(
            ui,
            &stage_id(stage, "ShaperLevel"),
            &format!("Stage {number} shaper level"),
            [
                shaper_area[0] + shaper_area[2] - 2.0 - geom.field_w,
                shaper_area[1] + geom.value_y,
                geom.field_w,
                value_font_h,
            ],
            Readout::Number { decimals: 1, suffix: " dB" },
            false,
            color,
            &format!("Stage {number} output level after the shaper."),
            Some(visible.clone()),
        );
        add_menu(
            ui,
            &stage_id(stage, "FilterType"),
            &format!("Stage {number} filter type"),
            [filter_area[0] + 2.0, filter_area[1] + geom.value_y, geom.menu_w, value_font_h],
            color,
            menu_font,
            &format!(
                "Stage {number} filter type: low-pass, band-pass, high-pass, notch, peak, morph, comb, resampling or dispersion."
            ),
            Some(visible.clone()),
        );
        add_value_field(
            ui,
            &stage_id(stage, "FilterResonance"),
            &format!("Stage {number} filter resonance"),
            [
                filter_area[0] + filter_area[2] - 2.0 - geom.field_w,
                filter_area[1] + geom.value_y,
                geom.field_w,
                value_font_h,
            ],
            Readout::Number { decimals: 2, suffix: "" },
            false,
            color,
            &format!("Stage {number} filter resonance."),
            Some(visible),
        );
    }
}

fn add_lfo_card(ui: &mut DeviceUi, area_x: f32, area_y: f32, card_x: f32, card_y: f32, second: bool) {
    let prefix = if second { "lfo2" } else { "lfo1" };
    let label = if second { "LFO 2" } else { "LFO 1" };
    let page = page_is(3);
    let x = area_x + card_x;
    let y = area_y + card_y;
    let mode_id = format!("{prefix}RateMode");
    let mode = || param_val(&mode_id);
    let synced_condition = || sum_terms(vec![mode().equals(1.0), mode().equals(2.0), mode().equals(3.0)]);
    add_menu(
        ui,
        &format!("{prefix}Wave"),
        &format!("{label} waveform"),
        [x + 8.0, y + 25.0, 64.0, 20.0],
        CYAN,
        8.6,
        &format!("{label} waveform: sine, triangle, square, ramp up or ramp down."),
        Some(page.clone()),
    );
    add_menu(
        ui,
        &mode_id,
        &format!("{label} rate mode"),
        [x + 76.0, y + 25.0, 52.0, 20.0],
        CYAN,
        8.2,
        &format!("{label} rate mode: free hertz, tempo synced, triplet, dotted or sixteenth notes."),
        Some(page.clone()),
    );
    add_value_field(
        ui,
        &format!("{prefix}Rate"),
        &format!("{label} rate"),
        [x + 132.0, y + 25.0, 42.0, 20.0],
        Readout::Number { decimals: 2, suffix: " Hz" },
        true,
        CYAN,
        &format!("{label} free-running rate in hertz."),
        Some(page.clone() * mode().equals(0.0)),
    );
    add_menu(
        ui,
        &format!("{prefix}Synced"),
        &format!("{label} synced rate"),
        [x + 132.0, y + 25.0, 42.0, 20.0],
        CYAN,
        8.4,
        &format!("{label} tempo-synced note length."),
        Some(page.clone() * synced_condition()),
    );
    add_value_field(
        ui,
        &format!("{prefix}Sixteenth"),
        &format!("{label} sixteenths"),
        [x + 132.0, y + 25.0, 42.0, 20.0],
        Readout::Number { decimals: 0, suffix: "" },
        false,
        CYAN,
        &format!("{label} rate in sixteenth notes."),
        Some(page.clone() * mode().equals(4.0)),
    );
    add_value_field(
        ui,
        &format!("{prefix}Morph"),
        &format!("{label} morph"),
        [x + 8.0, y + 57.0, 78.0, 20.0],
        Readout::Percent(0),
        false,
        CYAN,
        &format!("{label} morph: reshapes the waveform."),
        Some(page.clone()),
    );
    add_value_field(
        ui,
        &format!("{prefix}Smooth"),
        &format!("{label} smooth"),
        [x + 90.0, y + 57.0, 84.0, 20.0],
        Readout::Percent(0),
        false,
        CYAN,
        &format!("{label} smoothing: rounds the waveform's corners."),
        Some(page),
    );
}

fn add_modulation_page(ui: &mut DeviceUi, expanded: bool) {
    if !expanded {
        return;
    }
    let area_x = 190.0;
    let area_y = 28.0;
    let page = page_is(3);
    let mut backdrop = Vec::new();
    for (x, y, w, h, title) in [
        (0.0, 0.0, 182.0, 90.0, "LFO 1"),
        (188.0, 0.0, 182.0, 90.0, "LFO 2"),
        (0.0, 94.0, 182.0, 78.0, "Envelope"),
        (188.0, 94.0, 182.0, 78.0, "Noise"),
        (0.0, 176.0, 370.0, 38.0, ""),
    ] {
        backdrop.push(rect(x, y, w, h, alpha(BORDER, 175), 3.0));
        backdrop.push(rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, CONTROL, 2.0));
        if !title.is_empty() {
            backdrop.push(text(x + 8.0, y + 3.0, title, 9.0, alpha(TEXT, 200), TextAlign::Left));
        }
    }
    for (x, first, second) in [(8.0_f32, "Wave", "Morph"), (188.0 + 8.0, "Wave", "Morph")] {
        backdrop.push(text(x, 15.0, first, 8.0, alpha(TEXT, 155), TextAlign::Left));
        backdrop.push(text(x + 68.0, 15.0, "Mode", 8.0, alpha(TEXT, 155), TextAlign::Left));
        backdrop.push(text(x + 124.0, 15.0, "Rate", 8.0, alpha(TEXT, 155), TextAlign::Left));
        backdrop.push(text(x, 47.0, second, 8.0, alpha(TEXT, 155), TextAlign::Left));
        backdrop.push(text(x + 82.0, 47.0, "Smooth", 8.0, alpha(TEXT, 155), TextAlign::Left));
    }
    let env = (0.0, 94.0);
    for (x, label) in [(8.0, "Attack"), (50.0, "Release"), (134.0, "Thresh")] {
        backdrop.push(text(env.0 + x, env.1 + 15.0, label, 8.0, alpha(TEXT, 155), TextAlign::Left));
    }
    for (x, label) in [(8.0, "Gain"), (64.0, "Freq"), (120.0, "Width")] {
        backdrop.push(text(env.0 + x, env.1 + 45.0, label, 8.0, alpha(TEXT, 155), TextAlign::Left));
    }
    let noise = (188.0, 94.0);
    for (x, label) in [(8.0, "Type"), (76.0, "Mode"), (132.0, "Rate")] {
        backdrop.push(text(noise.0 + x, noise.1 + 15.0, label, 8.0, alpha(TEXT, 155), TextAlign::Left));
    }
    backdrop.push(text(noise.0 + 8.0, noise.1 + 47.0, "Smooth", 8.0, alpha(TEXT, 155), TextAlign::Left));
    for (x, label) in [(4.0, "Ext Sidechain"), (82.0, "SC Gain"), (150.0, "SC Mix"), (218.0, "Mod Amount")] {
        backdrop.push(text(x, 176.0 + 3.0, label, 8.0, alpha(TEXT, 155), TextAlign::Left));
    }
    ui.controls.push(graphic_control(
        "modulation_backdrop",
        "Modulation sources",
        [area_x, area_y, 370.0, 214.0],
        backdrop,
        Some(page.clone()),
    ));
    add_lfo_card(ui, area_x, area_y, 0.0, 0.0, false);
    add_lfo_card(ui, area_x, area_y, 188.0, 0.0, true);

    let noise_x = area_x + 188.0;
    let noise_y = area_y + 94.0;
    let noise_mode = || param_val("noiseRateMode");
    let noise_synced = || sum_terms(vec![noise_mode().equals(1.0), noise_mode().equals(2.0), noise_mode().equals(3.0)]);
    add_menu(
        ui,
        "noiseType",
        "Noise type",
        [noise_x + 8.0, noise_y + 25.0, 64.0, 20.0],
        CYAN,
        8.0,
        "Noise source: simplex, wander, sample and hold, or brown.",
        Some(page.clone()),
    );
    add_menu(
        ui,
        "noiseRateMode",
        "Noise rate mode",
        [noise_x + 76.0, noise_y + 25.0, 52.0, 20.0],
        CYAN,
        8.2,
        "Noise rate mode: free hertz, tempo synced, triplet, dotted or sixteenth notes.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "noiseRate",
        "Noise rate",
        [noise_x + 132.0, noise_y + 25.0, 42.0, 20.0],
        Readout::Number { decimals: 2, suffix: " Hz" },
        true,
        CYAN,
        "Noise free-running rate in hertz.",
        Some(page.clone() * noise_mode().equals(0.0)),
    );
    add_menu(
        ui,
        "noiseSynced",
        "Noise synced rate",
        [noise_x + 132.0, noise_y + 25.0, 42.0, 20.0],
        CYAN,
        8.4,
        "Noise tempo-synced note length.",
        Some(page.clone() * noise_synced()),
    );
    add_value_field(
        ui,
        "noiseSixteenth",
        "Noise sixteenths",
        [noise_x + 132.0, noise_y + 25.0, 42.0, 20.0],
        Readout::Number { decimals: 0, suffix: "" },
        false,
        CYAN,
        "Noise rate in sixteenth notes.",
        Some(page.clone() * noise_mode().equals(4.0)),
    );
    add_value_field(
        ui,
        "noiseSmooth",
        "Noise smooth",
        [noise_x + 8.0, noise_y + 57.0, 84.0, 18.0],
        Readout::Percent(0),
        false,
        CYAN,
        "Noise smoothing: rounds jumps in the random source.",
        Some(page.clone()),
    );

    let env_x = area_x;
    let env_y = area_y + 94.0;
    add_value_field(
        ui,
        "envAttack",
        "Envelope attack",
        [env_x + 8.0, env_y + 25.0, 39.0, 18.0],
        Readout::Seconds(0),
        false,
        CYAN,
        "Envelope follower attack time.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "envRelease",
        "Envelope release",
        [env_x + 50.0, env_y + 25.0, 39.0, 18.0],
        Readout::Seconds(0),
        true,
        CYAN,
        "Envelope follower release time.",
        Some(page.clone()),
    );
    add_toggle(
        ui,
        "envHold",
        "Envelope hold",
        "Hold",
        [env_x + 92.0, env_y + 25.0, 39.0, 18.0],
        CYAN,
        8.5,
        "Hold the envelope follower at its peak for the attack time before it starts to release.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "envThreshold",
        "Envelope threshold",
        [env_x + 134.0, env_y + 25.0, 39.0, 18.0],
        Readout::Number { decimals: 0, suffix: " dB" },
        false,
        CYAN,
        "Envelope follower threshold.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "envGain",
        "Envelope gain",
        [env_x + 8.0, env_y + 54.0, 52.0, 18.0],
        Readout::Number { decimals: 1, suffix: " dB" },
        false,
        CYAN,
        "Envelope follower gain.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "envFrequency",
        "Envelope frequency",
        [env_x + 64.0, env_y + 54.0, 52.0, 18.0],
        Readout::Frequency(0),
        true,
        CYAN,
        "Band-pass frequency of the envelope follower's detector.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "envWidth",
        "Envelope width",
        [env_x + 120.0, env_y + 54.0, 52.0, 18.0],
        Readout::Number { decimals: 2, suffix: "" },
        false,
        CYAN,
        "Width of the envelope follower's detector band in octaves.",
        Some(page.clone()),
    );

    let row_y = area_y + 176.0 + 14.0;
    add_toggle(
        ui,
        "sidechainOn",
        "External sidechain",
        "Ext SC",
        [area_x + 4.0, row_y, 74.0, 20.0],
        CYAN,
        8.6,
        "External sidechain: drive the envelope follower from the key input instead of the audio input.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "sidechainGain",
        "Sidechain gain",
        [area_x + 82.0, row_y, 64.0, 20.0],
        Readout::Number { decimals: 1, suffix: " dB" },
        false,
        CYAN,
        "Sidechain key input gain.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "sidechainMix",
        "Sidechain mix",
        [area_x + 150.0, row_y, 64.0, 20.0],
        Readout::Percent(0),
        false,
        CYAN,
        "Sidechain mix: balance of the key input against the audio input in the envelope follower.",
        Some(page.clone()),
    );
    add_value_field(
        ui,
        "globalModAmount",
        "Global modulation amount",
        [area_x + 218.0, row_y, 70.0, 20.0],
        Readout::Percent(0),
        false,
        CYAN,
        "Global modulation amount: scales every modulation matrix cell.",
        Some(page.clone()),
    );
    ui.controls.push(page_button(
        "page_matrix_from_mod",
        "Modulation matrix",
        "Matrix",
        4,
        [area_x + 294.0, row_y, 72.0, 20.0],
        false,
        "Show the modulation matrix.",
        Some(page),
    ));
}

fn matrix_target_label(param_index: usize) -> String {
    INFO.params
        .get(param_index)
        .map(|p| p.name.as_ref().split_once(" / ").map_or_else(|| p.name.to_string(), |(target, _)| target.to_string()))
        .unwrap_or_default()
}

fn matrix_source_label(param_index: usize) -> String {
    INFO.params
        .get(param_index)
        .and_then(|p| p.name.as_ref().split_once(" / ").map(|(_, source)| source.to_string()))
        .unwrap_or_default()
}

fn matrix_visible() -> UiValue {
    sum_terms((4..=6).map(page_is).collect())
}

fn add_matrix_pages(ui: &mut DeviceUi, expanded: bool) {
    if !expanded {
        return;
    }
    let area_x = 190.0;
    let area_y = 28.0;
    let cell_x = 104.0;
    let cell_w = 59.0;
    let step = 63.0;
    let row_top = 31.0;
    let row_h = 15.0;
    for matrix_page in 0..3u16 {
        let page = 4 + matrix_page;
        let visible = page_is(page);
        let mut drawing = vec![
            text(4.0, 4.0, "MODULATION MATRIX", 10.0, alpha(TEXT, 210), TextAlign::Left),
            line(6.0, 30.0, 364.0, 30.0, alpha(BORDER, 130), 1.0),
            line(cell_x - 3.0, 30.0, cell_x - 3.0, 211.0, alpha(BORDER, 90), 1.0),
        ];
        for (i, row) in (0..12usize).enumerate() {
            let y = row_top + i as f32 * row_h;
            if i % 2 == 1 {
                drawing.push(rect(4.0, y, 362.0, row_h - 1.0, alpha(PANEL, 90), 1.0));
            }
            let target_index = usize::from(matrix_page) * 12 + row;
            let param_index = param::MATRIX_START + target_index * MATRIX_SOURCES;
            let label = matrix_target_label(param_index);
            drawing.push(text(8.0, y + 2.5, &label, 8.5, alpha(TEXT, 190), TextAlign::Left));
        }
        for source in 0..MATRIX_SOURCES {
            let param_index = param::MATRIX_START + source;
            let label = matrix_source_label(param_index);
            drawing.push(text(
                cell_x + source as f32 * step + cell_w * 0.5,
                19.0,
                &label,
                8.0,
                alpha(TEXT, 160),
                TextAlign::Center,
            ));
        }
        ui.controls.push(graphic_control(
            &format!("matrix_backdrop_{matrix_page}"),
            &format!("Modulation matrix page {}", matrix_page + 1),
            [area_x, area_y, 370.0, 214.0],
            drawing,
            Some(visible.clone()),
        ));
    }
    let matrix = matrix_visible();
    ui.controls.push(page_button(
        "page_mod_from_matrix",
        "Modulation sources",
        "Mod",
        3,
        [444.0, 29.0, 38.0, 16.0],
        false,
        "Show the modulation sources.",
        Some(matrix.clone()),
    ));
    for i in 0..3u16 {
        let page = 4 + i;
        ui.controls.push(page_button(
            &format!("page_matrix_{}", i + 1),
            &format!("Modulation matrix page {}", i + 1),
            &format!("{}", i + 1),
            page,
            [486.0 + i as f32 * 25.0, 29.0, 22.0, 16.0],
            false,
            &format!("Show modulation matrix page {}.", i + 1),
            Some(matrix.clone()),
        ));
    }
    for matrix_page in 0..3usize {
        let page = 4 + matrix_page as u16;
        let visible = page_is(page);
        for row in 0..12usize {
            let target_index = matrix_page * 12 + row;
            let param_index = param::MATRIX_START + target_index * MATRIX_SOURCES;
            for source in 0..MATRIX_SOURCES {
                let index = param_index + source;
                let Some(info) = INFO.params.get(index) else { continue };
                let id = info.id.as_ref();
                let name = info.name.as_ref();
                let target = matrix_target_label(param_index);
                let source_name = matrix_source_label(index);
                let color = source_color(source);
                let bounds =
                    [area_x + cell_x + source as f32 * step, area_y + row_top + row as f32 * row_h + 1.0, cell_w, 13.0];
                let normalized = norm_val(id, false);
                let bipolar = normalized * val(2.0) + val(-1.0);
                let half = val((cell_w - 2.0) * 0.5);
                let positive = max_val(bipolar.clone(), val(0.0)) * half.clone();
                let negative = min_val(bipolar, val(0.0)) * half.clone();
                let center_x = val(cell_w * 0.5);
                let mut drawing = vec![
                    rect(0.0, 0.0, cell_w, 13.0, alpha(BORDER, 190), 2.0),
                    rect(1.0, 1.0, cell_w - 2.0, 11.0, DISPLAY, 1.0),
                    Draw::Line {
                        from: [val(cell_w * 0.5), val(2.0)],
                        to: [val(cell_w * 0.5), val(11.0)],
                        color: alpha(BORDER, 150),
                        width: 1.0,
                    },
                    Draw::Rect {
                        rect: [center_x.clone(), val(3.0), positive, val(7.0)],
                        color: alpha(color, 215),
                        radius: 1.0,
                    },
                    Draw::Rect {
                        rect: [center_x + negative.clone(), val(3.0), negative * val(-1.0), val(7.0)],
                        color: alpha(color, 215),
                        radius: 1.0,
                    },
                ];
                drawing.push(Readout::Percent(0).draw(id, val(cell_w * 0.5), 2.0, 8.0, ON_DISPLAY, TextAlign::Center));
                ui.controls.push(custom_control(
                    id,
                    name,
                    &format!("{name}: how much {source_name} adds to {target}; negative values invert it."),
                    bounds,
                    UiGesture::Drag,
                    None,
                    Some(UiBinding::new(id)),
                    drawing,
                    Some(visible.clone()),
                ));
            }
        }
    }
}

fn add_compact_hint(ui: &mut DeviceUi) {
    let hint = sum_terms((3..=6).map(page_is).collect());
    let drawing = vec![
        text(185.0, 16.0, "MODULATION & MATRIX", 13.0, alpha(TEXT, 220), TextAlign::Center),
        text(
            185.0,
            42.0,
            "Open the expanded panel to edit the LFOs, envelope,",
            9.0,
            alpha(TEXT, 165),
            TextAlign::Center,
        ),
        text(
            185.0,
            56.0,
            "noise sources, sidechain and the modulation matrix.",
            9.0,
            alpha(TEXT, 165),
            TextAlign::Center,
        ),
    ];
    ui.controls.push(graphic_control(
        "compact_editor_hint",
        "Modulation editor hint",
        [190.0, 48.0, 370.0, 78.0],
        drawing,
        Some(hint.clone()),
    ));
    ui.controls.push(page_button(
        "open_editor",
        "Open the expanded editor",
        "Open editor",
        3,
        [330.0, 132.0, 90.0, 24.0],
        true,
        "Open the expanded panel on the modulation and matrix pages.",
        Some(hint),
    ));
}

fn build(expanded: bool) -> DeviceUi {
    let height = if expanded { EXPANDED_HEIGHT } else { COMPACT_HEIGHT };
    let body_top = if expanded { 24.0 } else { 22.0 };
    let mut ui = DeviceUi {
        size: [WIDTH, height],
        viewport_size: None,
        background: PANEL,
        assets: Vec::new(),
        layers: Vec::new(),
        controls: Vec::new(),
        hidden_parameters: INFO.params.iter().map(|p| p.id.to_string()).collect(),
        strip: false,
        accent_on: true,
        animate_when: None,
        presets: Vec::new(),
        style: None,
    };
    ui.controls.push(graphic_control(
        "backdrop",
        "Lion panel background",
        [0.0, 0.0, WIDTH, height],
        backdrop(expanded),
        None,
    ));
    ui.controls.push(graphic_control(
        "routing_multiband_marks",
        "Multi-band routing marks",
        [0.0, 0.0, WIDTH, height],
        routing_marks(expanded, body_top),
        Some(routing_is(3.0)),
    ));
    add_stage_tabs(&mut ui, expanded);
    add_mod_strip(&mut ui, expanded);
    add_power_toggle(
        &mut ui,
        if expanded { [4.0, body_top + 14.0, 16.0, 20.0] } else { [4.0, body_top + 10.0, 16.0, 18.0] },
    );
    add_input_controls(&mut ui, expanded);
    add_feedback_controls(&mut ui, expanded);
    add_global_controls(&mut ui, expanded);
    add_stage_pages(&mut ui, expanded);
    if expanded {
        add_modulation_page(&mut ui, expanded);
        add_matrix_pages(&mut ui, expanded);
    } else {
        add_compact_hint(&mut ui);
    }
    ui
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
