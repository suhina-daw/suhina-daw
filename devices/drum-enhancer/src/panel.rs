// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Drum Enhancer's panel: a compact three-column strip in the layout of the observed device,
//! drawn in the active theme's palette and accent color: a stack of Drive Type buttons, the
//! dials and value fields, and the Bass and Out meters with the Dry/Wet and Output readouts at
//! the right.

use suhina_device_sdk::builtin::{COMPACT_HEIGHT, Layout};
use suhina_device_sdk::ui::{
    CustomControl, DeviceUi, Draw, TextAlign, TextFormat, UiBinding, UiExpression, UiGesture, UiValue, Widget,
};

use crate::PARAMS;
use crate::readout;

/// The canvas is the width of the observed strip and the compact row's height.
pub const WIDTH: f32 = 352.0;
pub const HEIGHT: f32 = COMPACT_HEIGHT;

const BG: [u8; 4] = [3, 1, 2, 255];
const PANEL_BG: [u8; 4] = [3, 1, 3, 255];
const PANEL_EDGE: [u8; 4] = [3, 1, 4, 255];
const TRACK_BG: [u8; 4] = [3, 1, 4, 255];
const TRACK_INNER: [u8; 4] = [3, 1, 2, 255];
const TEXT: [u8; 4] = [3, 1, 1, 255];
const INK: [u8; 4] = [3, 1, 2, 255];
const RIM: [u8; 4] = [3, 1, 4, 255];
const KNOB_BG: [u8; 4] = [3, 1, 3, 255];
const KNOB_INNER: [u8; 4] = [3, 1, 2, 255];
const ORANGE: [u8; 4] = [3, 1, 5, 255];
const TEAL: [u8; 4] = [3, 1, 5, 255];
const TEAL_BORDER: [u8; 4] = [3, 1, 5, 255];
const TEAL_FILL: [u8; 4] = [3, 1, 3, 255];
const TEAL_BOX: [u8; 4] = [3, 1, 3, 255];
const GREEN: [u8; 4] = [3, 1, 5, 255];
const BUTTON_BG: [u8; 4] = [3, 1, 3, 255];
const BUTTON_EDGE: [u8; 4] = [3, 1, 4, 255];
const DIVIDER: [u8; 4] = [3, 1, 4, 255];
const SEGMENT: [u8; 4] = [3, 1, 4, 150];

/// The Drum Enhancer's panel layout.
pub fn layout() -> Layout {
    Layout { ui: Some(panel()), ..Layout::default() }
}

fn hidden_parameters() -> Vec<String> {
    PARAMS.iter().map(|parameter| parameter.id.to_string()).collect()
}

#[allow(clippy::too_many_arguments)]
fn push(
    ui: &mut DeviceUi,
    id: String,
    name: &str,
    bounds: [f32; 4],
    widget: Option<Widget>,
    gesture: UiGesture,
    x: Option<UiBinding>,
    y: Option<UiBinding>,
    drawing: Vec<Draw>,
    tooltip: &str,
) {
    ui.controls.push(CustomControl {
        id,
        name: name.into(),
        tooltip: tooltip.into(),
        bounds,
        widget,
        gesture,
        x,
        y,
        drawing,
        visible_when: None,
        active_when: None,
    });
}

fn text(x: f32, y: f32, value: &str, size: f32, align: TextAlign, color: [u8; 4]) -> Draw {
    Draw::Text {
        position: [x.into(), y.into()],
        text: value.into(),
        size,
        color,
        parameter: None,
        decimals: 0,
        align,
        format: TextFormat::Number,
    }
}

fn value_text(
    x: f32,
    y: f32,
    parameter: &str,
    format: TextFormat,
    decimals: usize,
    align: TextAlign,
    color: [u8; 4],
) -> Draw {
    Draw::Text {
        position: [x.into(), y.into()],
        text: String::new(),
        size: 9.0,
        color,
        parameter: Some(parameter.into()),
        decimals,
        align,
        format,
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32, color: [u8; 4], radius: f32) -> Draw {
    Draw::Rect { rect: [x.into(), y.into(), w.into(), h.into()], color, radius }
}

/// A parameter's value in `format`; percentages use a dotted readout with a space before %.
/// The host reads typed values from a bound `Draw::Text` and its format, so percentage controls
/// also carry a transparent bound text readout on the same line: `Draw::Value` alone would leave
/// them with the default `Number` format and interpret a typed percentage as a raw fraction.
fn value_at(
    x: f32,
    y: f32,
    parameter: &str,
    format: TextFormat,
    decimals: usize,
    align: TextAlign,
    color: [u8; 4],
) -> Vec<Draw> {
    if format == TextFormat::Percent {
        vec![
            Draw::Value {
                position: [x.into(), y.into()],
                value: UiValue::parameter(parameter, false) * UiValue::from(100.0),
                prefix: String::new(),
                suffix: " %".into(),
                color,
                size: 9.0,
                decimals,
                align,
            },
            Draw::Text {
                position: [x.into(), y.into()],
                text: String::new(),
                color: [3, 1, 1, 0],
                size: 9.0,
                parameter: Some(parameter.into()),
                decimals,
                align,
                format: TextFormat::Percent,
            },
        ]
    } else {
        vec![value_text(x, y, parameter, format, decimals, align, color)]
    }
}

fn equal(a: UiValue, b: f64) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Equal { a, b: UiValue::from(b as f32) }))
}

fn hidden_shift(condition: UiValue) -> UiValue {
    condition * UiValue::from(5000.0)
}

fn tooltip(_id: &str, description: &str) -> String {
    format!("{description} Double click resets to its default.")
}

/// A large accent-ringed knob with its caption above and value below, in a 72 × 50–52
/// cell. Dragging vertically turns it; the pointer follows the parameter's knob travel.
#[allow(clippy::too_many_arguments)]
fn knob(
    ui: &mut DeviceUi,
    id: &str,
    label: &str,
    bounds: [f32; 4],
    accent: [u8; 4],
    format: TextFormat,
    decimals: usize,
    logarithmic: bool,
    description: &str,
) {
    let [_, _, w, h] = bounds;
    let cx = w / 2.0;
    let cy = h / 2.0;
    let angle = UiValue::from(2.35) + UiValue::normalized(id, logarithmic) * UiValue::from(4.7);
    let radius = 13.0;
    let pointer_from = 4.5;
    let pointer_to = 11.5;
    let mut drawing = vec![
        text(cx, 0.0, label, 9.0, TextAlign::Center, TEXT),
        Draw::Arc {
            center: [cx.into(), cy.into()],
            radius: radius.into(),
            start: 2.35.into(),
            end: 7.05.into(),
            color: RIM,
            width: 2.5,
        },
        Draw::Arc {
            center: [cx.into(), cy.into()],
            radius: radius.into(),
            start: 2.35.into(),
            end: angle.clone(),
            color: accent,
            width: 2.5,
        },
        Draw::Circle { center: [cx.into(), cy.into()], radius: 10.5.into(), color: KNOB_BG },
        Draw::Circle { center: [cx.into(), cy.into()], radius: 8.0.into(), color: KNOB_INNER },
        Draw::Line {
            from: [
                UiValue::from(cx) + angle.clone().cos() * UiValue::from(pointer_from),
                UiValue::from(cy) + angle.clone().sin() * UiValue::from(pointer_from),
            ],
            to: [
                UiValue::from(cx) + angle.clone().cos() * UiValue::from(pointer_to),
                UiValue::from(cy) + angle.sin() * UiValue::from(pointer_to),
            ],
            color: accent,
            width: 2.0,
        },
    ];
    drawing.extend(value_at(cx, h - 13.0, id, format, decimals, TextAlign::Center, TEXT));
    let y = UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 };
    push(
        ui,
        format!("{id}_knob"),
        label,
        bounds,
        None,
        UiGesture::Drag,
        None,
        Some(y),
        drawing,
        &tooltip(id, description),
    );
}

/// A rectangular button that fills with the theme accent while `active` reads 1, with its label switching from
/// light to dark as it lights.
#[allow(clippy::too_many_arguments)]
fn button(
    ui: &mut DeviceUi,
    id: String,
    name: &str,
    caption: &str,
    bounds: [f32; 4],
    gesture: UiGesture,
    x: UiBinding,
    active: UiValue,
    description: &str,
) {
    let [_, _, w, h] = bounds;
    let active_fill = active.clone() * UiValue::from((w - 2.0).max(1.0));
    let inactive_text = UiValue::from(w / 2.0) + hidden_shift(active.clone());
    let active_text = UiValue::from(w / 2.0) + hidden_shift(UiValue::from(1.0) + active * UiValue::from(-1.0));
    let caption_y = (h - 9.0) / 2.0 - 0.5;
    let drawing = vec![
        rect(0.0, 0.0, w, h, BUTTON_EDGE, 3.0),
        rect(1.0, 1.0, w - 2.0, h - 2.0, BUTTON_BG, 2.0),
        Draw::Rect { rect: [1.0.into(), 1.0.into(), active_fill, (h - 2.0).into()], color: ORANGE, radius: 2.0 },
        Draw::Text {
            position: [inactive_text, caption_y.into()],
            text: caption.into(),
            size: 9.0,
            color: TEXT,
            parameter: None,
            decimals: 0,
            align: TextAlign::Center,
            format: TextFormat::Number,
        },
        Draw::Text {
            position: [active_text, caption_y.into()],
            text: caption.into(),
            size: 9.0,
            color: INK,
            parameter: None,
            decimals: 0,
            align: TextAlign::Center,
            format: TextFormat::Number,
        },
    ];
    push(ui, id, name, bounds, None, gesture, Some(x), None, drawing, description);
}

/// One of the three stacked Drive Type buttons.
fn drive_type_button(ui: &mut DeviceUi, index: f64, caption: &str, bounds: [f32; 4]) {
    let active = equal(UiValue::parameter("driveType", false), index);
    button(
        ui,
        format!("driveType_{index}"),
        &format!("Drive Type {caption}"),
        caption,
        bounds,
        UiGesture::Set(index as u16),
        UiBinding::new("driveType"),
        active,
        &format!("Select the {caption} drive curve."),
    );
}

/// An on/off button whose active state fills with the theme accent.
fn toggle_button(ui: &mut DeviceUi, id: &str, caption: &str, bounds: [f32; 4], description: &str) {
    let active = UiValue::parameter(id, false);
    button(
        ui,
        format!("{id}_button"),
        caption,
        caption,
        bounds,
        UiGesture::Toggle,
        UiBinding::new(id),
        active,
        description,
    );
}

/// A compact framed value field (Trim, Decay) with an accent frame and control fill.
fn value_box(
    ui: &mut DeviceUi,
    id: &str,
    format: TextFormat,
    decimals: usize,
    bounds: [f32; 4],
    fill: [u8; 4],
    description: &str,
) {
    let [_, _, w, h] = bounds;
    let mut drawing = vec![rect(0.0, 0.0, w, h, TEAL_BORDER, 3.0), rect(1.0, 1.0, w - 2.0, h - 2.0, fill, 2.0)];
    drawing.extend(value_at(w / 2.0, (h - 9.0) / 2.0 - 0.5, id, format, decimals, TextAlign::Center, TEXT));
    push(
        ui,
        format!("{id}_field"),
        id,
        bounds,
        None,
        UiGesture::Drag,
        None,
        Some(UiBinding::new(id)),
        drawing,
        &tooltip(id, description),
    );
}

fn readout(index: usize) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Readout { index: index as u8 }))
}

/// `base` less `offset`, the SDK value type having addition but no subtraction.
fn below(base: f32, offset: UiValue) -> UiValue {
    UiValue::from(base) + offset * UiValue::from(-1.0)
}

/// The right-hand meter panel: its ground, hairline rules and the static captions, in the local
/// coordinates of the `meter_ground` graphic control at `[258, 4]`.
fn meter_ground() -> Vec<Draw> {
    vec![
        rect(0.0, 0.0, 86.0, 160.0, PANEL_EDGE, 4.0),
        rect(1.0, 1.0, 84.0, 158.0, PANEL_BG, 3.0),
        text(21.0, 4.0, "Bass", 9.0, TextAlign::Center, TEXT),
        text(65.0, 4.0, "Out", 9.0, TextAlign::Center, TEXT),
        // Bass track.
        rect(15.0, 16.0, 12.0, 106.0, TRACK_BG, 2.0),
        rect(16.0, 17.0, 10.0, 104.0, TRACK_INNER, 1.0),
        // Stereo Out tracks.
        rect(59.0, 16.0, 5.0, 106.0, TRACK_BG, 1.0),
        rect(60.0, 17.0, 3.0, 104.0, TRACK_INNER, 0.0),
        rect(66.0, 16.0, 5.0, 106.0, TRACK_BG, 1.0),
        rect(67.0, 17.0, 3.0, 104.0, TRACK_INNER, 0.0),
    ]
}

/// The moving meter fills, the segmented overlays and the Bass percentage; drawn in a
/// passive graphic over the right panel.
fn meter_bars() -> Vec<Draw> {
    let bottom = 121.0; // local y of the inner tracks' bottom (bounds start at canvas y = 4)
    let height = 104.0;
    let bass_height = readout(readout::BASS) * UiValue::from(height);
    let left_height = readout(readout::OUT_LEFT) * UiValue::from(height);
    let right_height = readout(readout::OUT_RIGHT) * UiValue::from(height);
    let mut out = vec![Draw::Rect {
        rect: [16.0.into(), below(bottom, bass_height.clone()), 8.0.into(), bass_height],
        color: ORANGE,
        radius: 1.0,
    }];
    for (x, level) in [(60.0, left_height), (67.0, right_height)] {
        out.push(Draw::Rect {
            rect: [x.into(), below(bottom, level.clone()), 3.0.into(), level.clone()],
            color: GREEN,
            radius: 0.5,
        });
    }
    // Thin cap marks at the top of the Out bars, at the peak readout.
    out.push(Draw::Line {
        from: [60.0.into(), below(bottom, readout(readout::OUT_LEFT) * UiValue::from(height))],
        to: [63.0.into(), below(bottom, readout(readout::OUT_LEFT) * UiValue::from(height))],
        color: ORANGE,
        width: 1.5,
    });
    out.push(Draw::Line {
        from: [67.0.into(), below(bottom, readout(readout::OUT_RIGHT) * UiValue::from(height))],
        to: [70.0.into(), below(bottom, readout(readout::OUT_RIGHT) * UiValue::from(height))],
        color: ORANGE,
        width: 1.5,
    });
    // Segment hairlines over both meters.
    for step in 0..12 {
        let y = 16.0 + step as f32 * 8.5;
        if y < bottom {
            out.push(Draw::Line {
                from: [15.0.into(), y.into()],
                to: [27.0.into(), y.into()],
                color: SEGMENT,
                width: 1.0,
            });
            out.push(Draw::Line {
                from: [59.0.into(), y.into()],
                to: [71.0.into(), y.into()],
                color: SEGMENT,
                width: 1.0,
            });
        }
    }
    out
}

fn panel() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [WIDTH, HEIGHT],
        viewport_size: Some([WIDTH, HEIGHT]),
        background: BG,
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };

    let layers = vec![
        Draw::Line { from: [97.0.into(), 3.0.into()], to: [97.0.into(), 165.0.into()], color: DIVIDER, width: 1.0 },
        Draw::Line { from: [178.0.into(), 3.0.into()], to: [178.0.into(), 165.0.into()], color: DIVIDER, width: 1.0 },
        Draw::Line { from: [255.0.into(), 3.0.into()], to: [255.0.into(), 165.0.into()], color: DIVIDER, width: 1.0 },
        text(53.0, 100.0, "Trim", 9.0, TextAlign::Center, TEXT),
        text(184.0, 99.0, "Decay", 9.0, TextAlign::Left, TEXT),
    ];
    ui.layers = layers;

    // The right-hand meter panel's ground is a passive graphic control rather than a layer, so
    // its palette rects keep their colors under themes that style `device-panel` backgrounds.
    push(
        &mut ui,
        "meter_ground".into(),
        "Meter ground",
        [258.0, 4.0, 86.0, 160.0],
        Some(Widget::Graphic { drawing: meter_ground() }),
        UiGesture::Drag,
        None,
        None,
        vec![],
        "",
    );

    // Column 1: Drive, its type, Trim and Comp.
    knob(
        &mut ui,
        "drive",
        "Drive",
        [17.0, 0.0, 72.0, 52.0],
        ORANGE,
        TextFormat::Percent,
        0,
        false,
        "Drive amount into the selected distortion curve.",
    );
    drive_type_button(&mut ui, 0.0, "Soft", [20.0, 53.0, 66.0, 15.0]);
    drive_type_button(&mut ui, 1.0, "Medium", [20.0, 69.0, 66.0, 15.0]);
    drive_type_button(&mut ui, 2.0, "Hard", [20.0, 85.0, 66.0, 15.0]);
    value_box(
        &mut ui,
        "trim",
        TextFormat::Number,
        2,
        [20.0, 113.0, 66.0, 16.0],
        TEAL_FILL,
        "Input trim before the compressor and drive.",
    );
    toggle_button(&mut ui, "comp", "Comp", [20.0, 139.0, 66.0, 18.0], "Fixed compressor before the drive stage.");

    // Column 2: Crunch, Damp and Transients.
    knob(
        &mut ui,
        "crunch",
        "Crunch",
        [101.0, 0.0, 72.0, 50.0],
        ORANGE,
        TextFormat::Percent,
        1,
        false,
        "Mid-high band saturation.",
    );
    knob(
        &mut ui,
        "damp",
        "Damp",
        [101.0, 50.0, 72.0, 52.0],
        TEAL,
        TextFormat::Frequency,
        2,
        true,
        "Low-pass filter corner that removes highs from the distortion.",
    );
    knob(
        &mut ui,
        "transients",
        "Transients",
        [101.0, 102.0, 72.0, 52.0],
        ORANGE,
        TextFormat::Number,
        2,
        false,
        "Transient shaping above 100 Hz; positive lifts the tail, negative tightens it.",
    );

    // Column 3: Boom, Freq, Decay and Audition.
    knob(
        &mut ui,
        "boom",
        "Boom",
        [180.0, 0.0, 72.0, 50.0],
        ORANGE,
        TextFormat::Percent,
        1,
        false,
        "Low-end resonance amount.",
    );
    knob(
        &mut ui,
        "boomFrequency",
        "Freq",
        [180.0, 50.0, 72.0, 52.0],
        TEAL,
        TextFormat::Frequency,
        1,
        true,
        "Frequency of the Boom resonance.",
    );
    value_box(
        &mut ui,
        "boomDecay",
        TextFormat::Percent,
        0,
        [184.0, 112.0, 64.0, 18.0],
        TEAL_BOX,
        "Decay time of the Boom resonance.",
    );
    toggle_button(&mut ui, "boomAudition", "Audition", [184.0, 136.0, 64.0, 18.0], "Solo the Boom resonator branch.");

    // Right panel: meters and their readouts, then Output and Dry/Wet.
    push(
        &mut ui,
        "meters".into(),
        "Bass and Out meters",
        [258.0, 4.0, 86.0, 122.0],
        Some(Widget::Graphic { drawing: meter_bars() }),
        UiGesture::Drag,
        None,
        None,
        vec![],
        "Bass shows the Boom resonator's level; Out shows the output peak left and right.",
    );
    push(
        &mut ui,
        "bass_meter_value".into(),
        "Bass meter value",
        [258.0, 128.0, 42.0, 16.0],
        Some(Widget::Graphic {
            drawing: vec![Draw::Value {
                position: [21.0.into(), 2.0.into()],
                value: readout(readout::BASS) * UiValue::from(100.0),
                prefix: String::new(),
                suffix: " %".into(),
                color: TEXT,
                size: 9.0,
                decimals: 1,
                align: TextAlign::Center,
            }],
        }),
        UiGesture::Drag,
        None,
        None,
        vec![],
        "Bass meter level.",
    );
    push(
        &mut ui,
        "output_field".into(),
        "Output",
        [302.0, 128.0, 42.0, 16.0],
        None,
        UiGesture::Drag,
        None,
        Some(UiBinding::new("output")),
        vec![value_text(21.0, 2.0, "output", TextFormat::Number, 2, TextAlign::Center, ORANGE)],
        &tooltip("output", "Output level of the processed side."),
    );
    let mut mix_drawing = vec![text(0.0, 4.0, "Dry / Wet", 9.0, TextAlign::Left, TEXT)];
    mix_drawing.extend(value_at(50.0, 4.0, "mix", TextFormat::Percent, 0, TextAlign::Left, TEAL));
    push(
        &mut ui,
        "mix_field".into(),
        "Dry/Wet",
        [260.0, 147.0, 84.0, 17.0],
        None,
        UiGesture::Drag,
        None,
        Some(UiBinding::new("mix")),
        mix_drawing,
        &tooltip("mix", "Balance of the processed and dry signals."),
    );

    ui
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::INFO;

    #[test]
    fn the_panel_loads_and_places_every_parameter_inside_it() {
        let loaded = layout().panel(&INFO).unwrap();
        let canvas = loaded.ui.as_ref().unwrap();
        assert_eq!(canvas.size, [WIDTH, HEIGHT]);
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
        assert_eq!(canvas.hidden_parameters.len(), INFO.params.len());
    }

    #[test]
    fn percent_controls_keep_a_bound_text_readout_for_typed_values() {
        let canvas = layout().panel(&INFO).unwrap().ui.unwrap();
        for id in ["drive", "crunch", "boom", "boomDecay", "mix"] {
            let control = canvas
                .controls
                .iter()
                .find(|c| {
                    c.x.as_ref().is_some_and(|b| b.parameter == id) || c.y.as_ref().is_some_and(|b| b.parameter == id)
                })
                .unwrap_or_else(|| panic!("{id} has no control"));
            assert!(
                control.drawing.iter().any(|draw| matches!(
                    draw,
                    Draw::Text { parameter: Some(parameter), format: TextFormat::Percent, .. }
                        if parameter == id
                )),
                "{id} has no bound percent text readout"
            );
        }
    }

    #[test]
    fn no_two_controls_overlap() {
        let canvas = layout().panel(&INFO).unwrap().ui.unwrap();
        let passive = |control: &CustomControl| matches!(control.widget, Some(Widget::Graphic { .. }));
        for (i, a) in canvas.controls.iter().enumerate() {
            for b in canvas.controls.iter().skip(i + 1) {
                if passive(a) || passive(b) {
                    continue;
                }
                let ([ax, ay, aw, ah], [bx, by, bw, bh]) = (a.bounds, b.bounds);
                let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                assert!(apart, "{} overlaps {}", a.id, b.id);
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    struct Box2 {
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    }

    impl Box2 {
        fn overlaps(self, other: Box2) -> bool {
            self.left < other.right && other.left < self.right && self.top < other.bottom && other.top < self.bottom
        }
    }

    fn drawn_width(text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.6
    }

    fn drawn_box(draw: &Draw, origin: [f32; 2]) -> Option<Box2> {
        let at = |value: &UiValue| value.evaluate(&|_, _, _| 0.0);
        let around = |x: f32, y: f32, half_w: f32, half_h: f32| Box2 {
            left: origin[0] + x - half_w,
            top: origin[1] + y - half_h,
            right: origin[0] + x + half_w,
            bottom: origin[1] + y + half_h,
        };
        let text_box = |x: f32, y: f32, text: &str, size: f32, align: TextAlign| {
            let width = drawn_width(text, size);
            let (left, right) = match align {
                TextAlign::Center => (x - width / 2.0, x + width / 2.0),
                TextAlign::Left => (x, x + width),
            };
            Box2 { left: origin[0] + left, top: origin[1] + y, right: origin[0] + right, bottom: origin[1] + y + size }
        };
        Some(match draw {
            Draw::Rect { rect, .. } => {
                let (x, y, w, h) = (at(&rect[0]), at(&rect[1]), at(&rect[2]), at(&rect[3]));
                Box2 { left: origin[0] + x, top: origin[1] + y, right: origin[0] + x + w, bottom: origin[1] + y + h }
            }
            Draw::Circle { center, radius, .. } | Draw::Arc { center, radius, .. } => {
                let r = at(radius);
                around(at(&center[0]), at(&center[1]), r, r)
            }
            Draw::Line { from, to, width, .. } => {
                let (x0, y0, x1, y1) = (at(&from[0]), at(&from[1]), at(&to[0]), at(&to[1]));
                let half = width * 0.5;
                Box2 {
                    left: origin[0] + x0.min(x1) - half,
                    top: origin[1] + y0.min(y1) - half,
                    right: origin[0] + x0.max(x1) + half,
                    bottom: origin[1] + y0.max(y1) + half,
                }
            }
            Draw::Text { position, text, size, align, parameter, .. } => {
                let shown = if parameter.is_some() { "0000" } else { text.as_str() };
                text_box(at(&position[0]), at(&position[1]), shown, *size, *align)
            }
            Draw::Value { position, value: _, prefix, suffix, size, align, .. } => {
                let shown = format!("{prefix}00.0{suffix}");
                text_box(at(&position[0]), at(&position[1]), &shown, *size, *align)
            }
            _ => return None,
        })
    }

    #[test]
    fn no_caption_layer_is_covered_by_a_control_drawing() {
        let canvas = layout().panel(&INFO).unwrap().ui.unwrap();
        for caption in &canvas.layers {
            let Draw::Text { position, text, size, align, .. } = caption else { continue };
            let at = |value: &UiValue| value.evaluate(&|_, _, _| 0.0);
            let width = drawn_width(text, *size);
            let (left, right) = match align {
                TextAlign::Center => (at(&position[0]) - width / 2.0, at(&position[0]) + width / 2.0),
                TextAlign::Left => (at(&position[0]), at(&position[0]) + width),
            };
            let caption_box = Box2 { left, top: at(&position[1]), right, bottom: at(&position[1]) + *size };
            for control in &canvas.controls {
                let control_origin = [control.bounds[0], control.bounds[1]];
                let graphic = match &control.widget {
                    Some(Widget::Graphic { drawing }) => drawing.as_slice(),
                    _ => &[],
                };
                for draw in control.drawing.iter().chain(graphic) {
                    if let Some(drawn) = drawn_box(draw, control_origin)
                        && caption_box.overlaps(drawn)
                    {
                        panic!("caption {text:?} ({caption_box:?}) is covered by control {} ({drawn:?})", control.id);
                    }
                }
            }
        }
    }
}
