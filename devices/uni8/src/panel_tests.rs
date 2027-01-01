// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::INFO;
use crate::panel::COMPACT_WIDTH;
use crate::params::{LFO_WAVES, OSC_WAVES, VOICE_MODES};
use suhina_device_sdk::builtin::COMPACT_HEIGHT;
use suhina_device_sdk::ui::{DeviceUi, Draw, TextFormat, UiGesture, Widget};

fn panel() -> std::sync::Arc<DeviceUi> {
    let loaded = layout().panel(&INFO).expect("layout loads");
    loaded.ui.expect("compact canvas")
}

#[test]
fn the_panel_loads_and_binds_every_parameter() {
    let canvas = panel();
    assert_eq!(canvas.size, [COMPACT_WIDTH, COMPACT_HEIGHT]);
    assert_eq!(canvas.hidden_parameters.len(), INFO.params.len());
    for parameter in INFO.params.iter() {
        assert!(canvas.hidden_parameters.contains(&parameter.id.to_string()), "{} hidden", parameter.id);
    }
    for control in &canvas.controls {
        let [x, y, w, h] = control.bounds;
        assert!(w >= 8.0 && h >= 8.0, "{} too small", control.id);
        assert!(x >= 0.0 && y >= 0.0 && x + w <= canvas.size[0] && y + h <= canvas.size[1], "{} outside", control.id);
    }
    let bound: std::collections::HashSet<&str> = canvas
        .controls
        .iter()
        .flat_map(|control| [control.x.as_ref(), control.y.as_ref()].into_iter().flatten())
        .map(|binding| binding.parameter.as_str())
        .collect();
    for parameter in INFO.params.iter() {
        assert!(bound.contains(&*parameter.id), "{} is not bound on the panel", parameter.id);
    }
}

#[test]
fn the_panel_has_a_live_oscillator_mix_scope() {
    let canvas = panel();
    let scope = canvas.controls.iter().find(|control| control.id == "osc_mix_scope").expect("mix scope");
    assert!(matches!(
        &scope.widget,
        Some(Widget::OscillatorMixScope { sources, noise: Some(noise) })
            if sources.len() == 3
                && sources[0].wave == "osc1_wave"
                && sources[1].wave == "osc2_wave"
                && sources[2].wave == "sub_wave"
                && sources[0].gain == "osc1_level"
                && sources[1].gain == "osc2_level"
                && sources[2].gain == "sub_level"
                && sources[0].pulse_width.as_deref() == Some("osc1_pulse_width")
                && sources[1].pulse_width.as_deref() == Some("osc2_pulse_width")
                && sources[0].detune.as_deref() == Some("osc1_coarse")
                && sources[0].detune_cents.as_deref() == Some("osc1_fine")
                && sources[1].detune.as_deref() == Some("osc2_coarse")
                && sources[1].detune_cents.as_deref() == Some("osc2_fine")
                && sources[2].octave_offset == Some(-1.0)
                && noise.gain == "noise_level"
    ));
}

#[test]
fn the_panel_uses_flat_section_separators() {
    let canvas = panel();
    let chrome = canvas.controls.iter().find(|control| control.id == "chrome").expect("panel chrome");
    let Some(Widget::Graphic { drawing }) = &chrome.widget else { panic!("panel chrome is a drawing") };
    assert!(
        !drawing.iter().any(|draw| matches!(draw, Draw::Rect { .. })),
        "the panel draws flat sections and separators, not cards"
    );
    for x in [344.0f32, 500.0, 616.0, 816.0, 936.0] {
        assert!(
            drawing.iter().any(|draw| matches!(
                draw,
                Draw::Line { from, to, width, .. }
                    if from[0].evaluate(&|_, _, _| 0.) == x
                        && to[0].evaluate(&|_, _, _| 0.) == x
                        && *width == 1.0
            )),
            "missing separator at {x}"
        );
    }
}

#[test]
fn oscillator_and_filter_modes_use_lit_set_buttons() {
    let canvas = panel();
    for (param, labels) in [("osc1_wave", &OSC_WAVES[..]), ("osc2_wave", &OSC_WAVES[..])] {
        for (index, label) in labels.iter().enumerate() {
            let found = canvas.controls.iter().any(|control| {
                control.x.as_ref().is_some_and(|binding| binding.parameter == param)
                    && control.gesture == UiGesture::Set(index as u16)
                    && matches!(&control.widget, Some(Widget::Button { label: text, .. }) if text == *label)
            });
            assert!(found, "{param} option {label} is missing");
        }
    }
    for (index, label) in ["Low", "Band", "High"].iter().enumerate() {
        let found = canvas.controls.iter().any(|control| {
            control.x.as_ref().is_some_and(|binding| binding.parameter == "filter_mode")
                && control.gesture == UiGesture::Set(index as u16)
                && matches!(&control.widget, Some(Widget::Button { label: text, .. }) if text == *label)
        });
        assert!(found, "filter mode {label} is missing");
    }
}

#[test]
fn unison_spread_is_dimmed_when_not_in_unison_mode() {
    let canvas = panel();
    let unison = canvas
        .controls
        .iter()
        .find(|control| control.y.as_ref().is_some_and(|binding| binding.parameter == "unison_spread"))
        .expect("unison spread control");
    assert!(matches!(unison.widget, Some(Widget::Dial { .. })), "Unison Spread is a ringed dial");
    let active = unison.active_when.as_ref().expect("unison spread has an active_when rule");
    assert!(active.reason.to_lowercase().contains("unison"));
    let evaluate = |mode: f64| active.condition.evaluate(&|id, _, _| if id == "voice_mode" { mode } else { 0.0 });
    assert_eq!(evaluate(0.0), 0.0, "Poly dims Unison Spread");
    assert_eq!(evaluate(1.0), 0.0, "Mono dims Unison Spread");
    assert!(evaluate(2.0) > 0.0, "Unison enables Unison Spread");
    assert_eq!(VOICE_MODES, ["Poly", "Mono", "Unison"]);
}

#[test]
fn legato_and_lfo_sync_dim_controls_without_an_effect() {
    let canvas = panel();
    let legato = canvas
        .controls
        .iter()
        .find(|control| control.x.as_ref().is_some_and(|binding| binding.parameter == "legato"))
        .expect("legato toggle");
    let rule = legato.active_when.as_ref().expect("legato active_when");
    let evaluate = |mode: f64| rule.condition.evaluate(&|id, _, _| if id == "voice_mode" { mode } else { 0.0 });
    assert_eq!((evaluate(0.0), evaluate(1.0) > 0.0, evaluate(2.0)), (0.0, true, 0.0));

    let rate = canvas
        .controls
        .iter()
        .find(|control| control.y.as_ref().is_some_and(|binding| binding.parameter == "lfo_rate"))
        .expect("lfo rate dial");
    let rule = rate.active_when.as_ref().expect("lfo rate active_when");
    let evaluate = |sync: f64| rule.condition.evaluate(&|id, _, _| if id == "lfo_sync" { sync } else { 0.0 });
    assert!(evaluate(0.0) > 0.0, "free-running rate is active when Sync is off");
    assert_eq!(evaluate(1.0), 0.0, "free-running rate dims when Sync is on");

    let synced = canvas
        .controls
        .iter()
        .find(|control| control.x.as_ref().is_some_and(|binding| binding.parameter == "lfo_synced_rate"))
        .expect("synced rate menu");
    let visible = synced.visible_when.as_ref().expect("synced rate visible_when");
    let evaluate = |sync: f64| visible.evaluate(&|id, _, _| if id == "lfo_sync" { sync } else { 0.0 });
    assert_eq!(evaluate(0.0), 0.0);
    assert!(evaluate(1.0) > 0.0);
}

#[test]
fn modulators_and_midi_tabs_switch_between_editable_routing_tables() {
    use suhina_device_sdk::ui::PAGE_ID;
    let canvas = panel();
    for (page, label) in [(0u16, "Modulators"), (1, "MIDI")] {
        let tab = canvas
            .controls
            .iter()
            .find(|control| control.id == format!("page_{page}"))
            .unwrap_or_else(|| panic!("missing {label} tab"));
        assert!(matches!(&tab.widget, Some(Widget::Button { label: text, .. }) if text == label), "{label} tab label");
        assert_eq!(tab.gesture, UiGesture::Set(page));
        assert!(tab.x.as_ref().is_some_and(|binding| binding.parameter == PAGE_ID), "{label} tab binds #page");
        assert!(tab.visible_when.is_none());
    }
    let visible_on = |control: &suhina_device_sdk::ui::CustomControl, page: f64| {
        control
            .visible_when
            .as_ref()
            .is_none_or(|when| when.evaluate(&|id, _, _| if id == PAGE_ID { page } else { 0.0 }) > 0.0)
    };
    let texts = |id: &str| -> Vec<&str> {
        canvas
            .controls
            .iter()
            .find(|control| control.id == id)
            .and_then(|control| match &control.widget {
                Some(Widget::Graphic { drawing }) => Some(drawing),
                _ => None,
            })
            .into_iter()
            .flatten()
            .filter_map(|draw| match draw {
                Draw::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    };
    let modulators = texts("page_0_chrome");
    for heading in ["Target", "LFO", "Filter env"] {
        assert!(modulators.contains(&heading), "missing Modulators column {heading}");
    }
    for target in ["Cutoff", "Pitch", "Pulse width"] {
        assert!(modulators.contains(&target), "missing Modulators row {target}");
    }
    assert_eq!(modulators.iter().filter(|text| **text == "-").count(), 2, "Modulators dashes");
    let midi = texts("page_1_chrome");
    for heading in ["Target", "Key", "Velocity", "Aftertouch"] {
        assert!(midi.contains(&heading), "missing MIDI column {heading}");
    }
    for target in ["Cutoff", "Volume"] {
        assert!(midi.contains(&target), "missing MIDI row {target}");
    }
    assert_eq!(midi.iter().filter(|text| **text == "-").count(), 1, "MIDI dashes");
    let page_chrome =
        |id: &str| canvas.controls.iter().find(|control| control.id == id).unwrap_or_else(|| panic!("missing {id}"));
    assert!(visible_on(page_chrome("page_0_chrome"), 0.0) && !visible_on(page_chrome("page_0_chrome"), 1.0));
    assert!(visible_on(page_chrome("page_1_chrome"), 1.0) && !visible_on(page_chrome("page_1_chrome"), 0.0));
    for (parameter, page) in [
        ("lfo_filter_amount", 0.0),
        ("filter_env_amount", 0.0),
        ("lfo_pitch_amount", 0.0),
        ("lfo_pwm_amount", 0.0),
        ("filter_key_track", 1.0),
        ("vel_to_filter", 1.0),
        ("at_to_filter", 1.0),
        ("vel_to_amp", 1.0),
        ("at_to_amp", 1.0),
    ] {
        let cell = canvas
            .controls
            .iter()
            .find(|control| control.id == format!("mod_{parameter}"))
            .unwrap_or_else(|| panic!("missing routing cell for {parameter}"));
        assert!(cell.y.as_ref().is_some_and(|binding| binding.parameter == parameter), "{parameter} cell is not bound");
        assert_eq!(cell.gesture, UiGesture::Drag, "{parameter} cell is editable");
        assert!(cell.widget.is_none());
        assert!(
            matches!(cell.drawing.first(), Some(Draw::Value { suffix, .. }) if suffix.contains('%')),
            "{parameter} cell shows a percentage"
        );
        assert!(
            cell.drawing.iter().any(|draw| matches!(
                draw,
                Draw::Text { parameter: Some(id), format: TextFormat::Percent, .. } if id.as_str() == parameter
            )),
            "{parameter} cell has a bound percent text readout for typed values"
        );
        assert!(visible_on(cell, page), "{parameter} shows on its page");
        assert!(!visible_on(cell, 1.0 - page), "{parameter} hides on the other page");
    }
    for parameter in ["filter_env_amount", "filter_key_track"] {
        let count = canvas
            .controls
            .iter()
            .filter(|control| {
                [control.x.as_ref(), control.y.as_ref()]
                    .into_iter()
                    .flatten()
                    .any(|binding| binding.parameter == parameter)
            })
            .count();
        assert_eq!(count, 1, "{parameter} has one control in the routing table only");
    }
}

#[test]
fn lfo_wave_menu_offers_the_five_documented_shapes() {
    assert_eq!(LFO_WAVES, ["Sine", "Triangle", "Saw", "Square", "S&H"]);
    let canvas = panel();
    let wave = canvas
        .controls
        .iter()
        .find(|control| control.x.as_ref().is_some_and(|binding| binding.parameter == "lfo_wave"))
        .expect("lfo wave menu");
    assert!(matches!(wave.widget, Some(Widget::Menu)));
    let parameter = INFO.params.iter().find(|parameter| parameter.id == "lfo_wave").expect("lfo_wave parameter");
    let suhina_device_api::ParamKind::Choice(labels) = &parameter.kind else {
        panic!("lfo_wave is a choice");
    };
    assert_eq!(labels.iter().collect::<Vec<_>>(), LFO_WAVES);
}
