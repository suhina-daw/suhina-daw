// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::INFO;
use suhina_device_sdk::ui::Widget;

#[test]
fn both_canvases_load_and_the_editor_binds_every_parameter() {
    let loaded = layout().panel(&INFO).expect("layout loads");
    let compact = loaded.ui.as_ref().expect("compact canvas");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    assert_eq!(compact.size, [COMPACT_WIDTH, COMPACT_HEIGHT]);
    assert_eq!(expanded.size, [EXPANDED_WIDTH, EXPANDED_HEIGHT]);
    assert_eq!(compact.hidden_parameters.len(), INFO.params.len());
    assert_eq!(expanded.hidden_parameters.len(), INFO.params.len());
    for canvas in [compact, expanded] {
        for control in &canvas.controls {
            let [x, y, w, h] = control.bounds;
            assert!(w >= 8.0 && h >= 8.0, "{}", control.id);
            assert!(x >= 0.0 && y >= 0.0 && x + w <= canvas.size[0] && y + h <= canvas.size[1], "{}", control.id);
        }
    }
    let bound: std::collections::HashSet<&str> = expanded
        .controls
        .iter()
        .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
        .map(|b| b.parameter.as_str())
        .collect();
    for parameter in INFO.params.iter() {
        assert!(bound.contains(&*parameter.id), "{} is not bound in the editor", parameter.id);
    }
    // The compact row draws only a subset; every parameter is still listed as drawn by the layout.
    let compact_bound: Vec<&str> = compact
        .controls
        .iter()
        .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
        .map(|b| b.parameter.as_str())
        .collect();
    assert!(compact_bound.contains(&"filter_freq"));
    assert!(compact_bound.contains(&"volume"));
    assert!(!compact_bound.contains(&"variation_seed"));
    assert!(expanded.controls.iter().any(|c| matches!(c.widget, Some(Widget::Dial { .. }))));
    assert!(compact.controls.iter().any(|c| c.id == "env1_graph"));
    for canvas in [compact, expanded] {
        for (prefix, id) in [("osc1", "osc1_scope"), ("osc2", "osc2_scope")] {
            let scope = canvas.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("missing {id}"));
            let expected_shape = (prefix == "osc1").then(|| format!("{prefix}_shape"));
            assert!(
                matches!(
                    &scope.widget,
                    Some(Widget::OscillatorScope { wave, shape })
                        if *wave == format!("{prefix}_wave") && *shape == expected_shape
                ),
                "scope for {prefix}"
            );
        }
        assert!(
            canvas.controls.iter().any(|c| matches!(
                &c.widget,
                Some(Widget::ModulationScope {
                    shape,
                    amount: Some(amount),
                    enabled: Some(enabled),
                }) if shape == "lfo_wave" && amount == "lfo_amount" && enabled == "lfo_on"
            )),
            "modulation scope"
        );
        assert!(canvas.controls.iter().any(|c| c.id == "lfo_on_toggle"), "LFO On toggle");
    }
    let lfo2_scope = expanded.controls.iter().find(|c| c.id == "lfo2_scope").expect("LFO 2 scope");
    assert!(matches!(
        &lfo2_scope.widget,
        Some(Widget::ModulationScope { shape, amount: Some(amount), enabled: Some(enabled) })
            if shape == "lfo2_wave" && amount == "lfo2_amount" && enabled == "lfo2_on"
    ));
    for id in ["sub_on", "sub_oct", "sub_gain", "sub_to_filter", "lfo2_on", "lfo2_rate", "lfo2_amount"] {
        assert!(
            expanded.controls.iter().any(|c| [&c.x, &c.y].into_iter().flatten().any(|b| b.parameter == id)),
            "{id} is not bound in the expanded editor"
        );
    }
    let mix = compact.controls.iter().find(|c| c.id == "osc_mix_scope").unwrap();
    assert!(matches!(
        &mix.widget,
        Some(Widget::OscillatorMixScope { sources, noise: Some(noise) })
            if sources.len() == 2
                && sources[0].wave == "osc1_wave"
                && sources[1].wave == "osc2_wave"
                && sources[1].detune.as_deref() == Some("osc2_detune")
                && noise.gain == "noise_gain"
                && noise.enabled.as_deref() == Some("noise_on")
    ));
    // Lit toggles fill with the theme accent and swap their label to Off when silent.
    for canvas in [compact, expanded] {
        assert!(canvas.accent_on);
        for toggle in canvas.controls.iter().filter(|c| c.gesture == UiGesture::Toggle) {
            assert!(matches!(&toggle.widget, Some(Widget::Button { off_label: Some(off), .. }) if off == "Off"));
        }
    }
    // The compact LFO Rate control follows the active rate mode: Rate, Ratio, Time or Sync.
    let compact_lfo = loaded.ui.as_ref().expect("compact canvas");
    let binds = |control: &CustomControl, id: &str| control.y.as_ref().is_some_and(|binding| binding.parameter == id);
    let rate = compact_lfo.controls.iter().find(|c| binds(c, "lfo_rate")).expect("lfo_rate dial");
    let ratio = compact_lfo.controls.iter().find(|c| binds(c, "lfo_ratio")).expect("lfo_ratio dial");
    let time = compact_lfo.controls.iter().find(|c| binds(c, "lfo_time")).expect("lfo_time dial");
    let sync = compact_lfo
        .controls
        .iter()
        .find(|c| {
            matches!(c.widget, Some(Widget::Menu))
                && c.x.as_ref().is_some_and(|binding| binding.parameter == "lfo_sync")
        })
        .expect("lfo_sync menu");
    let visibility = |mode: f64| {
        let values = |id: &str, _: bool, _: bool| if id == "lfo_rate_mode" { mode } else { 0.0 };
        [rate, ratio, time, sync]
            .map(|control| control.visible_when.as_ref().is_some_and(|v| v.evaluate(&values) > 0.0))
    };
    assert_eq!(visibility(0.0), [true, false, false, false], "Rate mode");
    assert_eq!(visibility(1.0), [false, true, false, false], "Ratio mode");
    assert_eq!(visibility(2.0), [false, false, true, false], "Time mode");
    assert_eq!(visibility(3.0), [false, false, false, true], "Sync mode");
    for control in [rate, ratio, time] {
        assert!(matches!(control.widget, Some(Widget::Dial { .. })), "active rate modes are dials");
    }
    assert!(matches!(sync.widget, Some(Widget::Menu)), "Sync is a division menu");
    for control in [rate, ratio, time, sync] {
        assert!(control.bounds[0] >= 0.0 && control.bounds[0] + control.bounds[2] <= COMPACT_WIDTH);
        assert!(control.bounds[1] >= 0.0 && control.bounds[1] + control.bounds[3] <= COMPACT_HEIGHT);
    }
    assert!(expanded.controls.iter().any(|c| matches!(
        &c.widget,
        Some(Widget::CyclingScope { tilt, hold }) if tilt == "env2_tilt" && hold == "env2_hold"
    )));
    for parameter in ["env1_attack", "env1_decay", "env1_sustain", "env1_release"] {
        assert!(
            compact.controls.iter().any(|c| c.y.as_ref().is_some_and(|b| b.parameter == parameter)),
            "compact keeps the {parameter} knob"
        );
    }
    // Both envelopes use the host-drawn ADSR widget while their A/S/D/R knobs remain.
    for (id, attack, decay, level, release) in [
        ("env1_graph", "env1_attack", "env1_decay", "env1_sustain", "env1_release"),
        ("env2_graph", "env2_attack", "env2_decay", "env2_sustain", "env2_release"),
    ] {
        let graph = expanded.controls.iter().find(|c| c.id == id).expect("envelope graph");
        assert!(matches!(
            &graph.widget,
            Some(Widget::Envelope { attack: a, decay: d, level: l, release: Some(r) })
                if a == attack && d == decay && l == level && r == release
        ));
        let knobs: Vec<&str> = expanded
            .controls
            .iter()
            .filter(|c| c.id.contains("_dial"))
            .flat_map(|c| c.y.as_ref().map(|b| b.parameter.as_str()))
            .collect();
        for param in [attack, decay, level, release] {
            assert!(knobs.contains(&param), "missing knob for {param}");
        }
    }
    let env2_graph = expanded.controls.iter().find(|c| c.id == "env2_graph").unwrap();
    assert!(env2_graph.visible_when.as_ref().is_some_and(|v| (v.evaluate(&|_, _, _| 0.) - 1.).abs() < 1e-6));
    let cycling = expanded.controls.iter().find(|c| c.name == "Cycling Envelope shape").unwrap();
    assert!(
        cycling.visible_when.as_ref().is_some_and(|v| (v.evaluate(&|id, _, _| if id == "env2_cycling" {
            1.
        } else {
            0.
        }) - 1.)
            .abs()
            < 1e-6)
    );
    for id in ["env2_ratio_number", "lfo_ratio_number"] {
        let field = expanded.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("missing {id}"));
        assert!(field.y.as_ref().is_some_and(|b| b.logarithmic), "{id} is not logarithmic");
    }
    // The Voice section's off/on toggles share the fourth column and bottom baseline of the
    // other expanded sections, aligned with the Variation dial above.
    let find = |canvas: &suhina_device_sdk::ui::DeviceUi, id: &str| {
        let c = canvas.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("missing {id}"));
        c.bounds
    };
    let variation = find(expanded, "variation_dial");
    let note_pb = find(expanded, "note_pb_toggle");
    let legato = find(expanded, "legato_toggle");
    let lfo_scope = find(expanded, "lfo_scope");
    for toggle in [note_pb, legato] {
        assert_eq!(toggle[0], variation[0], "left edges align with the Variation dial");
        assert_eq!(toggle[2], variation[2], "widths align with the Variation dial");
    }
    assert_eq!(legato[1] + legato[3], lfo_scope[1] + lfo_scope[3], "bottom baseline matches the LFO scope");
    assert_eq!(note_pb[1] + note_pb[3] + 6.0, legato[1], "the two toggles share one even gap");

    // Regression guard for the expanded layout: these controls used to overlap.
    for (a, b) in [
        ("env2_tilt_dial", "env2_rate_number"),
        ("env2_hold_dial", "env2_rate_number"),
        ("lfo_amount_mod_amount_dial", "lfo_scope"),
        ("vel_to_vol_dial", "legato_toggle"),
    ] {
        let find = |id: &str| {
            let c = expanded.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("missing {id}"));
            let [x, y, w, h] = c.bounds;
            (x, y, x + w, y + h)
        };
        let (ax, ay, ar, ab) = find(a);
        let (bx, by, br, bb) = find(b);
        assert!(
            ar <= bx || br <= ax || ab <= by || bb <= ay,
            "{a} {ax},{ay}..{ar},{ab} overlaps {b} {bx},{by}..{br},{bb}"
        );
    }
}

#[test]
fn tooltips_explain_controls_without_mouse_instructions() {
    let loaded = layout().panel(&INFO).expect("layout loads");
    for canvas in [loaded.ui.as_ref().unwrap(), loaded.expanded.as_ref().unwrap()] {
        for control in &canvas.controls {
            assert!(!control.tooltip.to_lowercase().contains("drag"), "{}: {}", control.id, control.tooltip);
            let bound = control.x.is_some() || control.y.is_some();
            if bound && !control.tooltip.is_empty() {
                assert!(control.tooltip.len() > 6, "{} says too little", control.id);
            }
        }
    }
}
