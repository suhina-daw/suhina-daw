// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Bus Compressor's panel: a compact analog-style face matching the observed layout of the
//! reference device's panel, with the accent and palette following the active Suhina theme. The
//! expanded panel carries the side-chain controls and Oversampling.
//!
//! Every color in the drawn face is a theme token: `[3, 1, 1]` text, `[3, 1, 2]` panel,
//! `[3, 1, 3]` control, `[3, 1, 4]` border, `[3, 1, 5]` accent, and `[3, 0, 1]` the dark display.

use suhina_device_sdk::builtin::{COMPACT_HEIGHT, Layout};
use suhina_device_sdk::ui::{
    CustomControl, DeviceUi, Draw, TextAlign, TextFormat, UiBinding, UiExpression, UiGesture, UiValue, Widget,
};

/// Panel dimensions.
pub const WIDTH: f32 = 460.0;
/// Canvas height.
pub const HEIGHT: f32 = COMPACT_HEIGHT;
/// Expanded strip dimensions.
pub const EXPANDED_WIDTH: f32 = 620.0;
pub const EXPANDED_HEIGHT: f32 = 150.0;

const TEXT: [u8; 4] = [3, 1, 1, 255];
const PANEL: [u8; 4] = [3, 1, 2, 255];
const CONTROL: [u8; 4] = [3, 1, 3, 255];
const BORDER: [u8; 4] = [3, 1, 4, 220];
const ACCENT: [u8; 4] = [3, 1, 5, 255];
const DISPLAY: [u8; 4] = [3, 0, 1, 255];
const MUTED: [u8; 4] = [3, 1, 1, 180];
const FAINT: [u8; 4] = [3, 1, 4, 150];

const START_ANGLE: f32 = 135.0_f32.to_radians();
const SWEEP: f32 = 270.0_f32.to_radians();
const METER_START: f32 = 200.0_f32.to_radians();
const METER_END: f32 = 340.0_f32.to_radians();

// Stepped dial geometry: the scale numbers sit clear of the ring and its tick marks, while
// staying inside the 56-point cell above the next dial's name.
const STEPPED_CENTER_DROP: f32 = 6.2;
const STEPPED_KNOB_RADIUS: f32 = 5.4;
const STEPPED_KNOB_INNER: f32 = 4.7;
const STEPPED_ARC_RADIUS: f32 = 8.2;
const STEPPED_ARC_WIDTH: f32 = 1.8;
const STEPPED_TICK_INNER: f32 = 9.4;
const STEPPED_TICK_OUTER: f32 = 10.0;
const STEPPED_LABEL_RADIUS: f32 = 20.2;
const STEPPED_LABEL_SIZE: f32 = 8.0;

fn add(a: UiValue, b: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Add { a, b }))
}

fn mul(a: UiValue, b: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Multiply { a, b }))
}

fn cos(v: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Cos { value: v }))
}

fn sin(v: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Sin { value: v }))
}

fn max(a: UiValue, b: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Max { a, b }))
}

fn min(a: UiValue, b: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Min { a, b }))
}

fn text(position: [f32; 2], body: &str, size: f32, align: TextAlign, color: [u8; 4]) -> Draw {
    Draw::Text {
        align,
        format: TextFormat::Number,
        position: [position[0].into(), position[1].into()],
        text: body.into(),
        color,
        size,
        parameter: None,
        decimals: 0,
    }
}

fn line(from: [f32; 2], to: [f32; 2], color: [u8; 4], width: f32) -> Draw {
    Draw::Line { from: [from[0].into(), from[1].into()], to: [to[0].into(), to[1].into()], color, width }
}

fn circle(center: [f32; 2], radius: f32, color: [u8; 4]) -> Draw {
    Draw::Circle { center: [center[0].into(), center[1].into()], radius: radius.into(), color }
}

fn rect(bounds: [f32; 4], color: [u8; 4], radius: f32) -> Draw {
    Draw::Rect { rect: bounds.map(UiValue::from), color, radius }
}

fn arc(center: [f32; 2], radius: f32, start: UiValue, end: UiValue, color: [u8; 4], width: f32) -> Draw {
    Draw::Arc { center: [center[0].into(), center[1].into()], radius: radius.into(), start, end, color, width }
}

/// Draws the pointer of a dial from `center`, `inner` to `outer` along the value's normalized
/// travel.
fn pointer(parameter: &str, center: [f32; 2], inner: f32, outer: f32) -> Vec<Draw> {
    let turn = add(UiValue::normalized(parameter, false), 0.0.into());
    let angle = add(mul(turn, SWEEP.into()), START_ANGLE.into());
    let at = |radius: f32| {
        [
            add(center[0].into(), mul(cos(angle.clone()), radius.into())),
            add(center[1].into(), mul(sin(angle.clone()), radius.into())),
        ]
    };
    vec![Draw::Line { from: at(inner), to: at(outer), color: TEXT, width: 1.8 }]
}

/// The active arc of a dial from the start of its travel to the value.
fn active_arc(parameter: &str, center: [f32; 2], radius: f32, width: f32) -> Draw {
    let angle = add(mul(UiValue::normalized(parameter, false), SWEEP.into()), START_ANGLE.into());
    arc(center, radius, START_ANGLE.into(), angle, ACCENT, width)
}

fn idle_arc(center: [f32; 2], radius: f32, width: f32) -> Draw {
    arc(center, radius, START_ANGLE.into(), (START_ANGLE + SWEEP).into(), BORDER, width)
}

/// Position of a point on a dial's circle at angle `angle` (radians) measured in screen space.
fn around(center: [f32; 2], radius: f32, angle: f32) -> [f32; 2] {
    [center[0] + radius * angle.cos(), center[1] + radius * angle.sin()]
}

/// One stepped dial cell with its scale ticks and numbers around the knob.
fn stepped_dial(id: &str, label: &str, bounds: [f32; 4], values: &[&str]) -> CustomControl {
    let [w, h] = [bounds[2], bounds[3]];
    // The dial sits low enough that its top scale label clears the name above it.
    let center = [w / 2.0, h / 2.0 + STEPPED_CENTER_DROP];
    let mut drawing = vec![
        text([center[0], 0.0], label, 8.5, TextAlign::Center, TEXT),
        // Knob body and rim.
        circle(center, STEPPED_KNOB_RADIUS, CONTROL),
        circle(center, STEPPED_KNOB_RADIUS, BORDER),
        circle(center, STEPPED_KNOB_INNER, CONTROL),
        idle_arc(center, STEPPED_ARC_RADIUS, STEPPED_ARC_WIDTH),
        active_arc(id, center, STEPPED_ARC_RADIUS, STEPPED_ARC_WIDTH),
    ];
    let count = values.len();
    for (i, value) in values.iter().enumerate() {
        let t = if count > 1 { i as f32 / (count - 1) as f32 } else { 0.0 };
        let angle = START_ANGLE + t * SWEEP;
        let tick_in = around(center, STEPPED_TICK_INNER, angle);
        let tick_out = around(center, STEPPED_TICK_OUTER, angle);
        drawing.push(line(tick_in, tick_out, BORDER, 1.0));
        let pos = around(center, STEPPED_LABEL_RADIUS, angle);
        drawing.push(text([pos[0], pos[1] - 3.0], value, STEPPED_LABEL_SIZE, TextAlign::Center, MUTED));
    }
    drawing.extend(pointer(id, center, 1.8, 6.5));
    CustomControl {
        active_when: None,
        id: id.into(),
        name: label.into(),
        tooltip: format!("{label}: drag vertically; Shift for precision; double click resets"),
        bounds,
        widget: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new(id)),
        drawing,
        visible_when: None,
    }
}

/// One continuous dial cell with its label and a readout box below.
fn value_dial(
    id: &str,
    label: &str,
    bounds: [f32; 4],
    center_y: f32,
    radius: f32,
    decimals: usize,
    format: TextFormat,
) -> CustomControl {
    let w = bounds[2];
    let h = bounds[3];
    let center = [w / 2.0, center_y];
    let box_y = h - 20.0;
    let mut drawing = vec![
        text([w / 2.0, 1.0], label, 8.5, TextAlign::Center, TEXT),
        circle(center, radius * 0.62, CONTROL),
        circle(center, radius * 0.62, BORDER),
        circle(center, radius * 0.56, CONTROL),
        idle_arc(center, radius, 2.0),
        active_arc(id, center, radius, 2.0),
    ];
    drawing.extend(pointer(id, center, 2.0, radius * 0.8));
    drawing.push(rect([4.0, box_y, w - 8.0, 18.0], DISPLAY, 3.0));
    drawing.push(Draw::Text {
        align: TextAlign::Center,
        format,
        position: [(w / 2.0).into(), (box_y + 4.0).into()],
        text: String::new(),
        parameter: Some(id.into()),
        color: TEXT,
        size: 9.0,
        decimals,
    });
    CustomControl {
        active_when: None,
        id: id.into(),
        name: label.into(),
        tooltip: format!("{label}: drag vertically; Shift for precision; double click resets"),
        bounds,
        widget: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new(id)),
        drawing,
        visible_when: None,
    }
}

/// The meter graphic: dark screen, arc scale 0 to 20 dB, and a needle driven by readout 0.
fn meter(bounds: [f32; 4]) -> CustomControl {
    let w = bounds[2];
    let h = bounds[3];
    let pivot = [w / 2.0, h - 4.0];
    let mut drawing = Vec::new();
    drawing.push(rect([0.0, 0.0, w, h], DISPLAY, 6.0));
    drawing.push(rect([1.0, 1.0, w - 2.0, h - 2.0], BORDER, 5.0));
    drawing.push(rect([2.0, 2.0, w - 4.0, h - 4.0], DISPLAY, 5.0));
    let center = [w / 2.0, h - 6.0];
    let scale_radius = 54.0;
    drawing.push(arc(center, scale_radius, METER_START.into(), METER_END.into(), BORDER, 1.4));
    for i in 0..=4 {
        let t = i as f32 / 4.0;
        let angle = METER_START + t * (METER_END - METER_START);
        let tick_in = around(center, scale_radius - 3.0, angle);
        let tick_out = around(center, scale_radius + 3.0, angle);
        drawing.push(line(tick_in, tick_out, TEXT, 1.4));
        let label = (i * 5).to_string();
        let pos = around(center, scale_radius + 13.0, angle);
        drawing.push(text([pos[0], pos[1] - 3.5], &label, 8.0, TextAlign::Center, MUTED));
    }
    let reduction = UiValue::Expression(Box::new(UiExpression::Readout { index: crate::readout::REDUCTION as u8 }));
    let clamped = min(max(reduction, 0.0.into()), 20.0.into());
    let angle = add(mul(clamped, ((METER_END - METER_START) / 20.0).into()), METER_START.into());
    let tip = [
        add(pivot[0].into(), mul(cos(angle.clone()), 51.0.into())),
        add(pivot[1].into(), mul(sin(angle.clone()), 51.0.into())),
    ];
    drawing.push(Draw::Line { from: [pivot[0].into(), pivot[1].into()], to: tip, color: ACCENT, width: 2.0 });
    drawing.push(circle(pivot, 4.0, CONTROL));
    drawing.push(circle(pivot, 2.0, ACCENT));
    CustomControl {
        active_when: None,
        id: "meter".into(),
        name: "Gain reduction meter".into(),
        tooltip: String::new(),
        bounds,
        widget: Some(Widget::Graphic { drawing }),
        gesture: UiGesture::Drag,
        x: None,
        y: None,
        drawing: Vec::new(),
        visible_when: None,
    }
}

/// The Clip LED: a dim dot always and an accent dot while readout 1 is on.
fn clip_indicator() -> Vec<CustomControl> {
    let bounds = [322.0, 5.0, 60.0, 20.0];
    let base = CustomControl {
        active_when: None,
        id: "clip_led".into(),
        name: "Clip indicator".into(),
        tooltip: String::new(),
        bounds,
        widget: Some(Widget::Graphic {
            drawing: vec![
                text([0.0, 4.0], "Clip", 8.5, TextAlign::Left, TEXT),
                circle([44.0, 10.0], 4.5, BORDER),
                circle([44.0, 10.0], 3.2, CONTROL),
            ],
        }),
        gesture: UiGesture::Drag,
        x: None,
        y: None,
        drawing: Vec::new(),
        visible_when: None,
    };
    let lit = CustomControl {
        active_when: None,
        id: "clip_led_lit".into(),
        name: "Clip indicator lit".into(),
        tooltip: String::new(),
        bounds,
        widget: Some(Widget::Graphic { drawing: vec![circle([44.0, 10.0], 3.2, ACCENT)] }),
        gesture: UiGesture::Drag,
        x: None,
        y: None,
        drawing: Vec::new(),
        visible_when: Some(UiValue::Expression(Box::new(UiExpression::Readout { index: crate::readout::CLIP as u8 }))),
    };
    vec![base, lit]
}

/// A small side-chain dial for the expanded strip.
fn small_dial(
    id: &str,
    label: &str,
    bounds: [f32; 4],
    format: TextFormat,
    decimals: usize,
    logarithmic: bool,
) -> CustomControl {
    CustomControl {
        active_when: None,
        id: id.into(),
        name: label.into(),
        tooltip: "Drag vertically; Shift for precision; double click resets".into(),
        bounds,
        widget: Some(Widget::Dial { label: label.into(), decimals, format, image: None, readout: None }),
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 }),
        drawing: Vec::new(),
        visible_when: None,
    }
}

fn toggle(parameter: &str, label: &str, bounds: [f32; 4]) -> CustomControl {
    CustomControl {
        active_when: None,
        id: parameter.into(),
        name: label.into(),
        tooltip: label.into(),
        bounds,
        widget: Some(Widget::Button { label: label.into(), off_label: None, indicator: false }),
        gesture: UiGesture::Toggle,
        x: Some(UiBinding::new(parameter)),
        y: None,
        drawing: Vec::new(),
        visible_when: None,
    }
}

fn choice_menu(parameter: &str, name: &str, bounds: [f32; 4]) -> CustomControl {
    CustomControl {
        active_when: None,
        id: parameter.into(),
        name: name.into(),
        tooltip: format!("{name}: choose a filter type"),
        bounds,
        widget: Some(Widget::Menu),
        gesture: UiGesture::Menu,
        x: Some(UiBinding::new(parameter)),
        y: None,
        drawing: Vec::new(),
        visible_when: None,
    }
}

fn hidden_parameters() -> Vec<String> {
    crate::INFO.params.iter().map(|p| p.id.to_string()).collect()
}

fn compact() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [WIDTH, HEIGHT],
        background: PANEL,
        accent_on: true,
        hidden_parameters: hidden_parameters(),
        ..DeviceUi::default()
    };
    // Static rail and dividers.
    ui.layers.push(line([18.0, 4.0], [18.0, HEIGHT - 4.0], BORDER, 1.0));
    ui.layers.push(line([111.0, 4.0], [111.0, HEIGHT - 4.0], FAINT, 1.0));
    ui.layers.push(line([320.0, 4.0], [320.0, HEIGHT - 4.0], FAINT, 1.0));
    for (i, letter) in "Sidechain".chars().enumerate() {
        ui.layers.push(text([8.5, 28.0 + i as f32 * 11.0], &letter.to_string(), 8.0, TextAlign::Center, MUTED));
    }
    // Small chevron at the foot of the rail.
    ui.layers.push(line([5.0, HEIGHT - 14.0], [8.5, HEIGHT - 9.0], MUTED, 1.4));
    ui.layers.push(line([12.0, HEIGHT - 14.0], [8.5, HEIGHT - 9.0], MUTED, 1.4));

    let left_x = 21.0;
    let cell_w = 90.0;
    ui.controls.push(stepped_dial("attack", "Attack", [left_x, 0.0, cell_w, 56.0], &crate::ATTACK_LABELS));
    ui.controls.push(stepped_dial("release", "Release", [left_x, 56.0, cell_w, 56.0], &crate::RELEASE_LABELS));
    ui.controls.push(stepped_dial("ratio", "Ratio", [left_x, 112.0, cell_w, 56.0], &crate::RATIO_LABELS));

    // Center top: meter; center bottom: Threshold and Makeup.
    ui.controls.push(meter([114.0, 4.0, 202.0, 84.0]));
    ui.controls.push(value_dial(
        "threshold",
        "Threshold",
        [114.0, 88.0, 99.0, 80.0],
        34.0,
        16.0,
        1,
        TextFormat::Number,
    ));
    ui.controls.push(value_dial("makeup", "Makeup", [215.0, 88.0, 99.0, 80.0], 34.0, 16.0, 2, TextFormat::Number));

    // Right column: Clip LED and Soft, then Range and Dry/Wet.
    ui.controls.extend(clip_indicator());
    ui.controls.push(CustomControl {
        active_when: None,
        id: "softClip".into(),
        name: "Soft clip".into(),
        tooltip: "Soft clip: rounds peaks above -2 dB to a -0.5 dB ceiling".into(),
        bounds: [384.0, 5.0, 68.0, 20.0],
        widget: Some(Widget::Button { label: "Soft".into(), off_label: None, indicator: false }),
        gesture: UiGesture::Toggle,
        x: Some(UiBinding::new("softClip")),
        y: None,
        drawing: Vec::new(),
        visible_when: None,
    });
    ui.controls.push(value_dial("range", "Range", [322.0, 26.0, 134.0, 66.0], 27.0, 14.0, 1, TextFormat::Number));
    ui.controls.push(value_dial("mix", "Dry/Wet", [322.0, 94.0, 134.0, 70.0], 29.0, 15.0, 0, TextFormat::Percent));
    ui
}

fn expanded() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [EXPANDED_WIDTH, EXPANDED_HEIGHT],
        background: PANEL,
        strip: true,
        accent_on: true,
        hidden_parameters: hidden_parameters(),
        ..DeviceUi::default()
    };
    ui.layers.push(text([12.0, 6.0], "SIDECHAIN", 8.5, TextAlign::Left, MUTED));
    ui.layers.push(line([12.0, 20.0], [EXPANDED_WIDTH - 12.0, 20.0], BORDER, 1.0));
    ui.controls.push(small_dial("sidechainGain", "Gain", [12.0, 26.0, 80.0, 82.0], TextFormat::Decibels, 1, false));
    ui.controls.push(small_dial("sidechainMix", "Dry/Wet", [96.0, 26.0, 80.0, 82.0], TextFormat::Percent, 0, false));
    ui.controls.push(toggle("sidechainListen", "Listen", [184.0, 34.0, 68.0, 22.0]));
    ui.controls.push(toggle("sidechainEQ", "EQ", [184.0, 66.0, 68.0, 22.0]));
    ui.controls.push(choice_menu("sidechainEQType", "EQ Type", [260.0, 34.0, 104.0, 22.0]));
    ui.controls.push(toggle("oversample", "Oversample", [260.0, 66.0, 104.0, 22.0]));
    ui.controls.push(small_dial(
        "sidechainEQFrequency",
        "Frequency",
        [372.0, 26.0, 80.0, 82.0],
        TextFormat::Frequency,
        0,
        true,
    ));
    ui.controls.push(small_dial("sidechainEQGain", "Gain", [456.0, 26.0, 80.0, 82.0], TextFormat::Decibels, 1, false));
    ui.controls.push(small_dial("sidechainEQQ", "Q", [540.0, 26.0, 68.0, 82.0], TextFormat::Number, 2, true));
    ui
}

/// The Bus Compressor's layout: the compact face and its side-chain strip.
pub fn layout() -> Layout {
    Layout { ui: Some(compact()), expanded: Some(expanded()), ..Layout::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::INFO;
    use suhina_device_sdk::ui::Widget;

    #[test]
    fn the_panel_loads_and_places_every_parameter() {
        let loaded = layout().panel(&INFO).unwrap();
        let canvas = loaded.ui.as_ref().unwrap();
        assert_eq!(canvas.size, [WIDTH, HEIGHT]);
        let strip = loaded.expanded.as_ref().unwrap();
        assert_eq!(strip.size, [EXPANDED_WIDTH, EXPANDED_HEIGHT]);
        for canvas in [canvas.as_ref(), strip.as_ref()] {
            for control in &canvas.controls {
                let [x, y, w, h] = control.bounds;
                assert!(x >= 0.0 && y >= 0.0, "{} is outside", control.id);
                assert!(x + w <= canvas.size[0] && y + h <= canvas.size[1], "{} is outside", control.id);
            }
        }
        let bound: Vec<String> = canvas
            .controls
            .iter()
            .chain(strip.controls.iter())
            .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
            .map(|b| b.parameter.clone())
            .collect();
        for parameter in INFO.params.iter() {
            assert!(bound.iter().any(|id| id == &*parameter.id), "{} has no control", parameter.id);
        }
        assert!(canvas.controls.iter().any(|c| matches!(c.widget, Some(Widget::Graphic { .. }))));
        assert!(
            canvas
                .controls
                .iter()
                .filter(|c| matches!(c.widget, Some(Widget::Graphic { .. })))
                .all(|c| c.tooltip.is_empty()),
            "Graphic controls cannot show tooltips"
        );
        let logarithmic = |id: &str| {
            INFO.params.iter().find(|p| &*p.id == id).is_some_and(|p| {
                matches!(p.kind, suhina_device_api::ParamKind::Continuous(suhina_device_api::Scale::Logarithmic))
            })
        };
        for control in canvas.controls.iter().chain(strip.controls.iter()) {
            for binding in [control.x.as_ref(), control.y.as_ref()].into_iter().flatten() {
                assert_eq!(binding.logarithmic, logarithmic(&binding.parameter), "{}", control.id);
            }
        }
        // Every control that takes input has its own bounds in its canvas.
        for canvas in [canvas, strip] {
            let active: Vec<_> = canvas.controls.iter().filter(|c| c.x.is_some() || c.y.is_some()).collect();
            for (i, a) in active.iter().enumerate() {
                for b in active.iter().skip(i + 1) {
                    let ([ax, ay, aw, ah], [bx, by, bw, bh]) = (a.bounds, b.bounds);
                    let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                    assert!(apart, "{} overlaps {}", a.id, b.id);
                }
            }
        }
    }

    /// A stepped dial's scale numbers stay clear of its ring and ticks and inside their cell.
    #[test]
    fn stepped_dial_scale_labels_clear_the_ring() {
        let dials = [
            ("Attack", crate::ATTACK_LABELS.as_slice()),
            ("Release", crate::RELEASE_LABELS.as_slice()),
            ("Ratio", crate::RATIO_LABELS.as_slice()),
        ];
        let bounds = [21.0, 0.0, 90.0, 56.0];
        let [w, h] = [bounds[2], bounds[3]];
        let center = [w / 2.0, h / 2.0 + STEPPED_CENTER_DROP];
        let ring_outer = STEPPED_ARC_RADIUS + STEPPED_ARC_WIDTH / 2.0;
        for (name, values) in dials {
            let dial = stepped_dial("dial", name, bounds, values);
            let mut seen = 0;
            for draw in &dial.drawing {
                let Draw::Text { position: [x, y], text, size, parameter: None, .. } = draw else { continue };
                if *size != STEPPED_LABEL_SIZE || !values.contains(&text.as_str()) {
                    continue;
                }
                let (UiValue::Number(x), UiValue::Number(y)) = (x, y) else {
                    panic!("{name}: label {text} is not at a fixed point")
                };
                seen += 1;
                let (x, y) = (*x, *y);
                // A generous glyph box: 0.62 em a character and 1.25 em tall.
                let half_w = text.chars().count() as f32 * *size * 0.62 / 2.0;
                let height = *size * 1.25;
                let (left, right) = (x - half_w, x + half_w);
                let (top, bottom) = (y, y + height);
                let near_x = center[0].clamp(left, right);
                let near_y = center[1].clamp(top, bottom);
                let distance = (near_x - center[0]).hypot(near_y - center[1]);
                assert!(
                    distance > ring_outer + 0.75,
                    "{name} label {text:?} touches the ring: {distance:.2} against {ring_outer:.2}"
                );
                assert!(
                    left >= 0.0 && right <= w && bottom <= h,
                    "{name} label {text:?} leaves its cell: x {left:.1}..{right:.1}, y {top:.1}..{bottom:.1}"
                );
            }
            assert_eq!(seen, values.len(), "{name}: a scale value has no label");
        }
    }
}
