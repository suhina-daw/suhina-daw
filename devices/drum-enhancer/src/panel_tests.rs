// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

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
