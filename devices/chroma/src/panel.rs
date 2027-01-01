// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Chroma's panel (docs/spec/chroma.md › The panel): a dark arc meter for gain reduction over a
//! compact output/ceiling bar, Loudness at the left, a prominent Freeze latch at the right and
//! the remaining controls along the bottom. It follows the SDK's widgets and theme tokens, so
//! the accent is the current theme's accent and the display uses the device-display tokens.
//! The layout is inspired by the compact hardware-style limiter panels that put one large meter
//! center stage, with a knob or two beneath it; its geometry and drawings are Chroma's own.

use suhina_device_sdk::builtin::{COMPACT_HEIGHT, Layout};
use suhina_device_sdk::ui::*;

/// The panel's width and height in logical pixels.
pub const WIDTH: f32 = 420.0;
/// The compact panel is the standard height.
pub const HEIGHT: f32 = COMPACT_HEIGHT;

const TEXT: [u8; 4] = [3, 1, 1, 255];
const MUTED: [u8; 4] = [3, 1, 1, 170];
const ACCENT: [u8; 4] = [3, 1, 5, 255];
const BORDER: [u8; 4] = [3, 1, 4, 255];
const BORDER_SOFT: [u8; 4] = [3, 1, 4, 190];
const DISPLAY: [u8; 4] = [3, 0, 1, 255];
const TOOLTIP: &str = "Drag vertically; Shift for precision; double click resets";

const LOUDNESS_BOUNDS: [f32; 4] = [4.0, 4.0, 92.0, 92.0];
const DISPLAY_BOUNDS: [f32; 4] = [102.0, 4.0, 220.0, 92.0];
const FREEZE_CAPTION_BOUNDS: [f32; 4] = [330.0, 10.0, 80.0, 14.0];
const FREEZE_BOUNDS: [f32; 4] = [330.0, 28.0, 80.0, 50.0];
const BOTTOM_Y: f32 = 98.0;
const BOTTOM_HEIGHT: f32 = 68.0;
const BOTTOM_MARGIN: f32 = 2.0;
const BOTTOM_CELL: f32 = (WIDTH - 2.0 * BOTTOM_MARGIN) / 6.0;

/// The layout of Chroma's panel (ADR 0021 › Amendment: device panels for built-in devices).
pub fn layout() -> Layout {
    Layout { ui: Some(panel()), ..Layout::default() }
}

fn number(value: f32) -> UiValue {
    UiValue::Number(value)
}

fn parameter(id: &str) -> UiValue {
    UiValue::parameter(id, false)
}

fn readout(index: u8) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Readout { index }))
}

fn min(a: UiValue, b: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Min { a, b }))
}

fn max(a: UiValue, b: UiValue) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Max { a, b }))
}

fn clamp01(value: UiValue) -> UiValue {
    max(number(0.0), min(number(1.0), value))
}

fn rect(x: f32, y: f32, width: UiValue, height: f32, color: [u8; 4], radius: f32) -> Draw {
    Draw::Rect { rect: [number(x), number(y), width, number(height)], color, radius }
}

fn text(x: f32, y: f32, label: &str, color: [u8; 4], size: f32, align: TextAlign) -> Draw {
    Draw::Text {
        position: [number(x), number(y)],
        text: label.into(),
        color,
        size,
        format: TextFormat::Number,
        parameter: None,
        decimals: 0,
        align,
    }
}

fn value(x: f32, y: f32, value: UiValue, prefix: &str, suffix: &str, color: [u8; 4], size: f32) -> Draw {
    Draw::Value {
        position: [number(x), number(y)],
        value,
        prefix: prefix.into(),
        suffix: suffix.into(),
        color,
        size,
        decimals: 1,
        align: TextAlign::Left,
    }
}

fn dial(
    id: &str,
    label: &str,
    bounds: [f32; 4],
    logarithmic: bool,
    format: TextFormat,
    decimals: usize,
) -> CustomControl {
    let mut control = CustomControl::widget(
        id,
        label,
        Widget::Dial { label: label.into(), decimals, format, image: None, readout: None },
        bounds,
    );
    control.tooltip = TOOLTIP.into();
    control.y = Some(UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 });
    control
}

fn panel() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [WIDTH, HEIGHT],
        accent_on: true,
        hidden_parameters: crate::INFO.params.iter().map(|p| p.id.to_string()).collect(),
        ..DeviceUi::default()
    };
    ui.controls.push(dial("loudness", "Loudness", LOUDNESS_BOUNDS, false, TextFormat::Decibels, 2));

    let mut display = CustomControl::widget(
        "meter",
        "Gain reduction and ceiling meter",
        Widget::Graphic { drawing: meter_drawing() },
        DISPLAY_BOUNDS,
    );
    display.tooltip =
        "Gain reduction on the arc, output level on the bar with the ceiling tick; Lookahead 2.50 ms.".into();
    ui.controls.push(display);

    ui.controls.push(CustomControl {
        active_when: None,
        id: "freeze_caption".into(),
        name: "Halo latch caption".into(),
        tooltip: String::new(),
        bounds: FREEZE_CAPTION_BOUNDS,
        widget: Some(Widget::Label { label: "HALO LATCH".into() }),
        gesture: UiGesture::Drag,
        x: None,
        y: None,
        drawing: Vec::new(),
        visible_when: None,
    });
    ui.controls.push(CustomControl {
        active_when: None,
        id: "freeze".into(),
        name: "Freeze".into(),
        tooltip: "Freeze: latch the Halo texture buffer; turning it off crossfades back to the live Halo.".into(),
        bounds: FREEZE_BOUNDS,
        widget: Some(Widget::Button { label: "Freeze".into(), off_label: None, indicator: false }),
        gesture: UiGesture::Toggle,
        x: Some(UiBinding::new("freeze")),
        y: None,
        drawing: Vec::new(),
        visible_when: None,
    });

    let bottom = [
        ("ceiling", "Ceiling", false, TextFormat::Decibels, 1usize),
        ("release", "Release", true, TextFormat::Seconds, 0),
        ("saturation", "Saturation", false, TextFormat::Percent, 0),
        ("color", "Color", false, TextFormat::Percent, 0),
        ("halo", "Halo", false, TextFormat::Percent, 0),
        ("residual", "Residual", false, TextFormat::Percent, 0),
    ];
    for (index, (id, label, log, format, decimals)) in bottom.into_iter().enumerate() {
        let x = BOTTOM_MARGIN + index as f32 * BOTTOM_CELL;
        ui.controls.push(dial(id, label, [x, BOTTOM_Y, BOTTOM_CELL, BOTTOM_HEIGHT], log, format, decimals));
    }
    ui
}

/// The display's graphic: a gain-reduction arc with 0/12/24 dB marks, live GR and output values,
/// the fixed 2.50 ms lookahead caption, and an output bar crossed by the ceiling tick.
fn meter_drawing() -> Vec<Draw> {
    let w = DISPLAY_BOUNDS[2];
    let h = DISPLAY_BOUNDS[3];
    let mut drawing =
        vec![rect(0.0, 0.0, number(w), h, BORDER, 6.0), rect(1.0, 1.0, number(w - 2.0), h - 2.0, DISPLAY, 5.0)];

    // Gain-reduction arc: 0 dB at the left, 12 dB at the top, 24 dB at the right.
    let cx = 112.0;
    let cy = 58.0;
    let radius = 36.0;
    let start = std::f64::consts::PI as f32;
    let span = std::f64::consts::PI as f32;
    let gr_share = clamp01(readout(crate::readout::GAIN_REDUCTION as u8) * number(1.0 / 24.0));
    let end = number(start) + gr_share.clone() * number(span);
    drawing.push(Draw::Arc {
        center: [number(cx), number(cy)],
        radius: number(radius),
        start: number(start),
        end: number(2.0 * start),
        color: BORDER_SOFT,
        width: 5.0,
    });
    drawing.push(Draw::Arc {
        center: [number(cx), number(cy)],
        radius: number(radius),
        start: number(start),
        end: end.clone(),
        color: ACCENT,
        width: 5.0,
    });
    let dot_x = number(cx) + end.clone().cos() * number(radius);
    let dot_y = number(cy) + end.sin() * number(radius);
    drawing.push(Draw::Circle { center: [dot_x.clone(), dot_y.clone()], radius: number(3.6), color: ACCENT });
    drawing.push(Draw::Circle { center: [dot_x, dot_y], radius: number(1.5), color: DISPLAY });
    drawing.push(text(cx - radius, cy + 9.0, "0", MUTED, 8.0, TextAlign::Center));
    drawing.push(text(cx, cy - radius - 15.0, "12", MUTED, 8.0, TextAlign::Center));
    drawing.push(text(cx + radius, cy + 9.0, "24", MUTED, 8.0, TextAlign::Center));

    // Live numbers along the top of the display.
    drawing.push(value(12.0, 8.0, readout(crate::readout::GAIN_REDUCTION as u8), "GR ", " dB", ACCENT, 10.0));
    drawing.push(value(150.0, 8.0, readout(crate::readout::OUTPUT as u8), "OUT ", " dB", MUTED, 9.0));

    // Lookahead and ceiling values just above the output bar.
    drawing.push(text(12.0, 68.0, "Lookahead", MUTED, 8.0, TextAlign::Left));
    drawing.push(text(58.0, 67.0, "2.50 ms", ACCENT, 9.0, TextAlign::Left));
    drawing.push(value(154.0, 67.0, parameter("ceiling"), "CEIL ", " dB", TEXT, 9.0));

    // Output bar (from −60 dBFS to 0 dBFS) with its ceiling marker.
    let bar_x = 10.0;
    let bar_width = w - 20.0;
    let bar_y = 84.0;
    drawing.push(rect(bar_x, bar_y, number(bar_width), 4.0, BORDER_SOFT, 2.0));
    let output_norm = clamp01((readout(crate::readout::OUTPUT as u8) + number(60.0)) * number(1.0 / 60.0));
    drawing.push(rect(bar_x, bar_y, output_norm * number(bar_width), 4.0, ACCENT, 2.0));
    let ceiling_norm = clamp01((parameter("ceiling") + number(60.0)) * number(1.0 / 60.0));
    let ceiling_x = number(bar_x) + ceiling_norm * number(bar_width);
    drawing.push(Draw::Line {
        from: [ceiling_x.clone(), number(bar_y - 3.0)],
        to: [ceiling_x, number(bar_y + 7.0)],
        color: TEXT,
        width: 1.5,
    });
    drawing
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::INFO;

    #[test]
    fn the_panel_loads_and_places_every_parameter_inside_it() {
        let loaded = layout().panel(&INFO).expect("Chroma panel loads");
        let canvas = loaded.ui.as_ref().expect("compact canvas");
        assert_eq!(canvas.size, [WIDTH, HEIGHT]);
        assert!(canvas.accent_on, "the active Freeze button uses the theme accent");
        for control in &canvas.controls {
            let [x, y, w, h] = control.bounds;
            assert!(x >= 0.0 && y >= 0.0, "{} is outside", control.id);
            assert!(x + w <= canvas.size[0] && y + h <= canvas.size[1], "{} is outside", control.id);
        }
        let bound: Vec<_> = canvas
            .controls
            .iter()
            .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
            .map(|b| b.parameter.as_str())
            .collect();
        for parameter in INFO.params.iter() {
            assert!(bound.contains(&&*parameter.id), "{} has no control", parameter.id);
        }
        assert!(canvas.controls.iter().any(|c| c.id == "freeze" && matches!(c.widget, Some(Widget::Button { .. }))));
        assert_eq!(canvas.hidden_parameters.len(), INFO.params.len());
        assert!(canvas.controls.iter().any(|c| matches!(c.widget, Some(Widget::Graphic { .. }))));
    }

    #[test]
    fn no_two_controls_overlap() {
        let canvas = layout().panel(&INFO).expect("Chroma panel loads").ui.expect("compact canvas");
        for (i, a) in canvas.controls.iter().enumerate() {
            for b in canvas.controls.iter().skip(i + 1) {
                let ([ax, ay, aw, ah], [bx, by, bw, bh]) = (a.bounds, b.bounds);
                let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                assert!(apart, "{} overlaps {}", a.id, b.id);
            }
        }
    }

    #[test]
    fn the_meter_reads_the_devices_live_values_and_parameter() {
        let canvas = layout().panel(&INFO).expect("Chroma panel loads").ui.expect("compact canvas");
        let display = canvas
            .controls
            .iter()
            .find_map(|c| match &c.widget {
                Some(Widget::Graphic { drawing }) => Some(drawing),
                _ => None,
            })
            .expect("meter graphic");
        let has_readout = |drawing: &[Draw]| {
            drawing.iter().any(|draw| match draw {
                Draw::Value { value, .. } => {
                    let text = format!("{value:?}");
                    text.contains("Readout")
                }
                _ => false,
            })
        };
        assert!(has_readout(display), "the display shows gain reduction and output readouts");
        let dump = format!("{canvas:?}");
        for token in ["Readout", "3, 1, 5", "3, 1, 4", "3, 0, 1"] {
            assert!(dump.contains(token), "the panel should reference theme tokens or readouts ({token})");
        }
    }
}
