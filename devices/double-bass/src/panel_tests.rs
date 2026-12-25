// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_device_sdk::ui::{UiGesture, Widget};

#[test]
fn both_canvases_load_and_bind_their_parameters() {
    let loaded = layout().panel(&INFO).expect("layout loads");
    let compact = loaded.ui.as_ref().expect("compact canvas");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    assert_eq!(compact.size, [920.0, 168.0]);
    assert_eq!(expanded.size, [1080.0, 330.0]);
    assert_eq!(compact.hidden_parameters.len(), INFO.params.len());
    assert_eq!(expanded.hidden_parameters.len(), INFO.params.len());
    assert!(compact.accent_on && expanded.accent_on);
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
        for toggle in canvas.controls.iter().filter(|c| c.gesture == UiGesture::Toggle) {
            assert!(matches!(&toggle.widget, Some(Widget::Button { off_label: Some(off), .. }) if off == "Off"));
        }
        let has_readout = canvas.controls.iter().any(|control| {
            control.name == "Expression value"
                && control.drawings().iter().any(|draw| matches!(draw, suhina_device_sdk::ui::Draw::Value { .. }))
        });
        assert!(has_readout, "expression readout missing");
    }
    let expanded_bound: std::collections::HashSet<&str> = expanded
        .controls
        .iter()
        .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
        .map(|b| b.parameter.as_str())
        .collect();
    for parameter in INFO.params.iter() {
        assert!(expanded_bound.contains(&*parameter.id), "{} is not bound in the expanded panel", parameter.id);
    }
    let mut compact_bound: Vec<&str> = compact
        .controls
        .iter()
        .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
        .map(|b| b.parameter.as_str())
        .collect();
    compact_bound.sort_unstable();
    compact_bound.dedup();
    let mut expected_compact = [
        "bow_force",
        "bow_speed",
        "bridge_distance",
        "rosin",
        "hair_tilt",
        "bow_engagement",
        "attack_sharpness",
        "finger_pressure",
        "vibrato_depth",
        "vibrato_rate",
        "vibrato_delay",
        "pressure_vibrato",
        "damping",
        "release",
        "body",
        "string_resonance",
        "volume",
        "pan",
        "mute",
        "pizzicato",
        "quality",
        "play_mode",
        "engine",
        "articulation",
        "performance_profile",
        "auto_bow",
        "post_on",
    ];
    expected_compact.sort_unstable();
    assert_eq!(compact_bound, expected_compact);
    assert!(expanded.controls.iter().any(|c| matches!(c.widget, Some(Widget::Graphic { .. }))));
    for id in [
        "bow_force",
        "bow_speed",
        "bridge_distance",
        "rosin",
        "bow_noise",
        "finger_pressure",
        "vibrato_depth",
        "vibrato_rate",
        "damping",
        "release",
        "body",
        "body_knock",
        "string_prep",
        "quality",
        "volume",
        "pan",
        "play_mode",
        "engine",
        "expression_cc",
        "legato_time",
        "vibrato_delay",
        "attack_sharpness",
        "humanize",
        "auto_bow",
        "expression_min",
        "expression_max",
        "bow_reversal",
        "shift_feathering",
        "string_crossing_dip",
        "legato_threshold",
        "hair_tilt",
        "stroke_variation",
        "bow_engagement",
        "articulation",
        "pressure_vibrato",
        "harmonic",
        "string_resonance",
        "body_air",
        "chord_roll",
        "mic_blend",
        "room",
        "finish",
        "post_on",
        "performance_profile",
    ] {
        assert!(
            expanded.controls.iter().any(|c| [&c.x, &c.y].into_iter().flatten().any(|b| b.parameter == id)),
            "{id} missing"
        );
    }
}

#[test]
fn spectral_unsupported_controls_are_disabled_with_a_reason() {
    let loaded = layout().panel(&INFO).expect("layout loads");
    let compact = loaded.ui.as_ref().expect("compact canvas");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    let unsupported =
        ["bow_force", "bow_speed", "rosin", "quality", "play_mode", "performance_profile", "body", "string_resonance"];
    let supported = ["bridge_distance", "release", "post_on", "engine", "articulation", "harmonic", "expression_cc"];
    for canvas in [compact, expanded] {
        for control in &canvas.controls {
            let bound: Vec<&str> =
                control.x.iter().chain(control.y.iter()).map(|binding| binding.parameter.as_str()).collect();
            if bound.iter().any(|id| unsupported.contains(id)) {
                assert!(control.disabled_when.is_some(), "{} should dim under Spectral", control.id);
                assert_eq!(control.disabled_tooltip, "Spectral engine does not support this");
            }
            if bound.iter().any(|id| supported.contains(id)) {
                assert!(control.disabled_when.is_none(), "{} should stay enabled under Spectral", control.id);
            }
        }
    }
    let control = expanded
        .controls
        .iter()
        .find(|c| c.x.iter().chain(c.y.iter()).any(|binding| binding.parameter == "bow_force"))
        .expect("bow force control");
    let condition = control.disabled_when.as_ref().expect("disabled condition");
    assert!(condition.evaluate(&|_, _, _| 1.0) > 0.0);
    assert!(condition.evaluate(&|_, _, _| 0.0) <= 0.0);
}
