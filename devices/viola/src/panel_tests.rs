// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_sdk::ui::{Draw, UiGesture, Widget};

#[test]
fn both_canvases_expose_every_parameter_without_laying_out_unused_controls() {
    let loaded = layout().panel(&INFO).expect("layout loads");
    let compact = loaded.ui.as_ref().expect("compact canvas");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    assert_eq!(compact.size, [408.0, 140.0]);
    assert_eq!(expanded.size, [428.0, 204.0]);
    assert_eq!(compact.hidden_parameters.len(), INFO.params.len());
    assert_eq!(expanded.hidden_parameters.len(), INFO.params.len());
    assert!(compact.accent_on && expanded.accent_on);
    let expected: Vec<&str> = vec![
        "articulation",
        "bow_noise",
        "bridge_distance",
        "expression_cc",
        "finish",
        "harmonic",
        "mic_blend",
        "mute",
        "pan",
        "pizzicato",
        "post_on",
        "release",
        "room",
        "vibrato_depth",
        "volume",
    ];
    for canvas in [compact, expanded] {
        for control in &canvas.controls {
            let [x, y, w, h] = control.bounds;
            assert!(w >= 8.0 && h >= 8.0, "{}", control.id);
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= canvas.size[0] + 1e-3 && y + h <= canvas.size[1] + 1e-3,
                "{}",
                control.id
            );
        }
        assert!(canvas.controls.iter().any(|c| matches!(c.widget, Some(Widget::Dial { .. }))));
        let expression = canvas.controls.iter().any(|control| {
            control.name == "Expression value"
                && control.drawings().iter().any(|drawing| matches!(drawing, Draw::Value { .. }))
        });
        assert!(expression, "Expression value graph missing");
        let toggle_names =
            [("mute", "Mute"), ("pizzicato", "Pizzicato"), ("harmonic", "Harmonic"), ("post_on", "Room / Finish")];
        let toggles: Vec<_> = canvas.controls.iter().filter(|c| c.gesture == UiGesture::Toggle).collect();
        assert_eq!(toggles.len(), toggle_names.len());
        for (id, caption) in toggle_names {
            let toggle = toggles
                .iter()
                .find(|c| c.x.as_ref().is_some_and(|binding| binding.parameter == id))
                .unwrap_or_else(|| panic!("{id} toggle missing"));
            assert!(
                matches!(&toggle.widget, Some(Widget::Button { label, off_label: None, indicator: false }) if label == caption),
                "{id} toggle must keep its caption {caption:?} when off"
            );
        }
        let mut bound: Vec<&str> = canvas
            .controls
            .iter()
            .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
            .map(|binding| binding.parameter.as_str())
            .collect();
        bound.sort_unstable();
        assert_eq!(bound, expected);
    }
}
