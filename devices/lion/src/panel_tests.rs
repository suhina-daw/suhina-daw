// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn visible(control: &CustomControl, value: &dyn Fn(&str) -> f64) -> bool {
    control
        .visible_when
        .as_ref()
        .is_none_or(|condition| condition.evaluate(&|id, _normalized, _logarithmic| value(id)) > 0.0)
}

fn is_interactive(control: &CustomControl) -> bool {
    control.x.is_some() || control.y.is_some()
}

fn assert_bounds_inside(canvas: &DeviceUi) {
    for control in &canvas.controls {
        let [x, y, w, h] = control.bounds;
        assert!(w >= 8.0 && h >= 8.0, "{}: too small {:?}", control.id, control.bounds);
        assert!(
            x >= 0.0 && y >= 0.0 && x + w <= canvas.size[0] + 1e-3 && y + h <= canvas.size[1] + 1e-3,
            "{}: outside the canvas {:?}",
            control.id,
            control.bounds
        );
    }
}

fn assert_no_visible_overlap(canvas: &DeviceUi, value: &dyn Fn(&str) -> f64, label: &str) {
    let controls: Vec<_> = canvas.controls.iter().filter(|c| is_interactive(c) && visible(c, value)).collect();
    for (i, a) in controls.iter().enumerate() {
        for b in controls.iter().skip(i + 1) {
            let ([ax, ay, aw, ah], [bx, by, bw, bh]) = (a.bounds, b.bounds);
            let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
            assert!(apart, "{label}: {} overlaps {} ({:?} / {:?})", a.id, b.id, a.bounds, b.bounds);
        }
    }
}

fn value_depth(v: &UiValue) -> usize {
    match v {
        UiValue::Number(_) => 0,
        UiValue::Expression(e) => 1 + expr_depth(e),
    }
}

fn expr_depth(e: &UiExpression) -> usize {
    match e {
        UiExpression::Parameter { .. } | UiExpression::Readout { .. } => 0,
        UiExpression::Exp { value }
        | UiExpression::Log { value }
        | UiExpression::Sin { value }
        | UiExpression::Cos { value } => value_depth(value),
        UiExpression::Add { a, b }
        | UiExpression::Multiply { a, b }
        | UiExpression::Equal { a, b }
        | UiExpression::Min { a, b }
        | UiExpression::Max { a, b }
        | UiExpression::Wave { shape: a, cycles: b } => value_depth(a).max(value_depth(b)),
    }
}

fn draw_depth(d: &Draw) -> usize {
    let values = |vals: &[UiValue]| vals.iter().map(value_depth).max().unwrap_or(0);
    match d {
        Draw::Rect { rect, .. } => values(rect),
        Draw::Circle { center, radius, .. } => values(center).max(value_depth(radius)),
        Draw::Line { from, to, .. } => values(from).max(values(to)),
        Draw::Path { points, .. } => points.iter().flat_map(|p| p.iter().map(value_depth)).max().unwrap_or(0),
        Draw::Arc { center, radius, start, end, .. } => {
            values(center).max(value_depth(radius)).max(value_depth(start)).max(value_depth(end))
        }
        Draw::Text { position, .. } => values(position),
        Draw::Value { position, value, .. } => values(position).max(value_depth(value)),
        Draw::Image { rect, .. } => values(rect),
        Draw::Gradient { rect, .. } => values(rect),
        Draw::Plot { from, to, top, bottom, y, .. } => {
            values(&[from.clone(), to.clone(), top.clone(), bottom.clone()]).max(value_depth(y))
        }
    }
}

#[test]
fn expressions_stay_within_the_sdk_depth_limit() {
    let mut controls = build(true).controls;
    controls.extend(build(false).controls);
    let mut deepest = 0;
    for c in &controls {
        for d in c.drawings().iter() {
            deepest = deepest.max(draw_depth(d));
        }
        if let Some(v) = &c.visible_when {
            deepest = deepest.max(value_depth(v));
        }
    }
    assert!(deepest <= 16, "a drawing expression nests {deepest} levels deep (limit 16)");
}

#[test]
fn both_canvases_validate_and_fit_their_canvases() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let compact = loaded.ui.as_ref().expect("compact canvas");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    assert_eq!(compact.size, [WIDTH, COMPACT_HEIGHT]);
    assert_eq!(expanded.size, [WIDTH, EXPANDED_HEIGHT]);
    assert_eq!(compact.hidden_parameters.len(), INFO.params.len());
    assert_eq!(expanded.hidden_parameters.len(), INFO.params.len());
    assert!(compact.accent_on && expanded.accent_on);
    assert_bounds_inside(compact);
    assert_bounds_inside(expanded);
    let hidden: std::collections::HashSet<&str> = INFO.params.iter().map(|parameter| parameter.id.as_ref()).collect();
    for canvas in [compact, expanded] {
        let listed: std::collections::HashSet<&str> = canvas.hidden_parameters.iter().map(String::as_str).collect();
        assert_eq!(listed, hidden, "hidden_parameters must name every parameter exactly");
        let mut ids = std::collections::HashSet::new();
        for control in &canvas.controls {
            assert!(ids.insert(&control.id), "duplicate control id {}", control.id);
        }
    }
}

#[test]
fn every_parameter_is_bound_on_the_expanded_canvas_and_reachable() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    let bound: std::collections::HashSet<&str> = expanded
        .controls
        .iter()
        .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
        .map(|b| b.parameter.as_str())
        .filter(|id| !id.starts_with('#'))
        .collect();
    for parameter in INFO.params.iter() {
        assert!(bound.contains(parameter.id.as_ref()), "{} is not bound on the expanded canvas", parameter.id);
    }
    // The compact panel keeps the primary controls close at hand.
    let compact = loaded.ui.as_ref().expect("compact canvas");
    let compact_bound: std::collections::HashSet<&str> = compact
        .controls
        .iter()
        .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
        .map(|b| b.parameter.as_str())
        .filter(|id| !id.starts_with('#'))
        .collect();
    for id in [
        "drive",
        "toneAmount",
        "routing",
        "lowCrossover",
        "highCrossover",
        "feedbackAmount",
        "compAmount",
        "output",
        "mix",
    ] {
        assert!(compact_bound.contains(id), "{id} is missing from the compact panel");
    }
    assert!(compact_bound.contains("sidechainOn"));
    // Every parameter-bound control is visible in at least one panel state, so no control
    // is permanently hidden by a page or rate-mode condition.
    let states: Vec<(u16, u16, u16)> = (0..=6u16)
        .map(|page| (page, 0, 1))
        .chain((0..=4u16).map(|feedback| (0, feedback, 1)))
        .chain((0..=4u16).map(|rate| (3, 0, rate)))
        .collect();
    for control in &expanded.controls {
        if !is_interactive(control)
            || ![control.x.as_ref(), control.y.as_ref()]
                .into_iter()
                .flatten()
                .any(|binding| !binding.parameter.starts_with('#'))
        {
            continue;
        }
        let shown = states.iter().any(|&(page, feedback, rate)| {
            visible(control, &|id| match id {
                PAGE_ID => f64::from(page),
                "routing" => 3.0,
                "feedbackTimeMode" => f64::from(feedback),
                "lfo1RateMode" | "lfo2RateMode" | "noiseRateMode" => f64::from(rate),
                _ => 0.0,
            })
        });
        assert!(shown, "{} is never visible", control.id);
    }
    // Stage 1's main controls are on page zero.
    for suffix in [
        "ShaperAmount",
        "ShaperBias",
        "ShaperLevel",
        "ShaperType",
        "FilterFrequency",
        "FilterResonance",
        "FilterType",
        "FilterPre",
        "ShaperOn",
        "FilterOn",
        "On",
    ] {
        let id = stage_id(0, suffix);
        assert!(compact_bound.contains(id.as_str()), "{id} is missing from the compact panel");
    }
}

#[test]
fn saved_pages_above_the_panels_last_page_show_stage_one() {
    for page in 7..=suhina_device_sdk::ui::MAX_PAGE {
        let shown = stage_page_visible(0).evaluate(&|id, _normalized, _logarithmic| match id {
            PAGE_ID => f64::from(page),
            "routing" => 3.0,
            _ => 0.0,
        });
        assert!(shown > 0.0, "saved page {page} leaves Lion's center card blank");
    }
}

#[test]
fn no_interactive_controls_overlap_in_any_page_state() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let compact = loaded.ui.as_ref().expect("compact canvas");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    for page in 0..=6u16 {
        let value = move |id: &str| -> f64 {
            if id == PAGE_ID {
                f64::from(page)
            } else {
                match id {
                    "feedbackTimeMode" => 0.0,
                    "lfo1RateMode" | "lfo2RateMode" | "noiseRateMode" => 1.0,
                    _ => 0.0,
                }
            }
        };
        assert_no_visible_overlap(compact, &value, &format!("compact page {page}"));
        assert_no_visible_overlap(expanded, &value, &format!("expanded page {page}"));
    }
    for mode in 0..=4u16 {
        let value = move |id: &str| -> f64 {
            if id == PAGE_ID {
                0.0
            } else if id == "feedbackTimeMode" {
                f64::from(mode)
            } else if id == "lfo1RateMode" || id == "lfo2RateMode" || id == "noiseRateMode" {
                1.0
            } else {
                0.0
            }
        };
        assert_no_visible_overlap(compact, &value, &format!("compact feedback mode {mode}"));
        assert_no_visible_overlap(expanded, &value, &format!("expanded feedback mode {mode}"));
    }
    for mode in 0..=4u16 {
        let value = move |id: &str| -> f64 {
            if id == PAGE_ID {
                3.0
            } else if id == "lfo1RateMode" || id == "lfo2RateMode" || id == "noiseRateMode" {
                f64::from(mode)
            } else {
                0.0
            }
        };
        assert_no_visible_overlap(expanded, &value, &format!("expanded rate mode {mode}"));
    }
}

#[test]
fn rate_and_feedback_mode_fields_switch_exactly() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    let visibility = |id: &str, page: f64, mode: f64, prefix: &str| -> bool {
        let control = expanded.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id}"));
        visible(control, &|key| match key {
            PAGE_ID => page,
            "lfo1RateMode" | "lfo2RateMode" | "noiseRateMode" if prefix != "feedback" => mode,
            "feedbackTimeMode" if prefix == "feedback" => mode,
            _ => 0.0,
        })
    };
    for prefix in ["lfo1", "lfo2", "noise"] {
        for mode in 0..=4u16 {
            let rate = visibility(&format!("{prefix}Rate"), 3.0, f64::from(mode), prefix);
            let synced = visibility(&format!("{prefix}Synced"), 3.0, f64::from(mode), prefix);
            let sixteenth = visibility(&format!("{prefix}Sixteenth"), 3.0, f64::from(mode), prefix);
            assert_eq!(rate, mode == 0, "{prefix} rate at mode {mode}");
            assert_eq!(synced, (1..=3).contains(&mode), "{prefix} synced at mode {mode}");
            assert_eq!(sixteenth, mode == 4, "{prefix} sixteenth at mode {mode}");
        }
    }
    for mode in 0..=4u16 {
        assert_eq!(visibility("feedbackTime", 0.0, f64::from(mode), "feedback"), mode == 0, "time {mode}");
        assert_eq!(
            visibility("feedbackSynced", 0.0, f64::from(mode), "feedback"),
            (1..=3).contains(&mode),
            "synced {mode}"
        );
        assert_eq!(visibility("feedbackNote", 0.0, f64::from(mode), "feedback"), mode == 4, "note {mode}");
    }
}

#[test]
fn filter_plot_follows_peak_gain_and_morph() {
    let evaluate = |kind: usize, peak: f64, morph: f64, x: f64| -> f32 {
        filter_curve_y(0, kind, 5.0, 60.0).evaluate(&|id, normalized, _| match id {
            PLOT_X_ID => x,
            "stage1FilterFrequency" if normalized => 0.5,
            "stage1FilterResonance" if normalized => 0.2,
            "stage1FilterMorph" if normalized => morph,
            "stage1FilterPeak" if !normalized => peak,
            _ => 0.0,
        })
    };
    let center = 35.0;
    let boost = evaluate(4, 12.0, 0.0, 0.5);
    let cut = evaluate(4, -12.0, 0.0, 0.5);
    assert!(boost < center - 10.0 && cut > center + 10.0, "Peak plot boost {boost}, cut {cut}");
    let low = evaluate(5, 0.0, 0.0, 0.75);
    let high = evaluate(5, 0.0, 0.5, 0.75);
    assert!(low > center && high < center, "Morph low/high {low} {high}");
    let band = evaluate(5, 0.0, 0.25, 0.5);
    let notch = evaluate(5, 0.0, 0.75, 0.5);
    assert!(band < center - 10.0 && notch > center + 10.0, "Morph band/notch {band} {notch}");
    assert!((evaluate(5, 0.0, 1.0, 0.75) - low).abs() < 0.1, "Morph returns to low-pass");
    for x in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let flat = evaluate(8, 0.0, 0.0, x);
        assert!((flat - center).abs() < 1e-4, "Dispersion is all-pass, flat at x {x}: {flat}");
    }
}

#[test]
fn stage_filter_morph_field_shows_a_plain_number() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    for stage in 0..3usize {
        let control = expanded
            .controls
            .iter()
            .find(|c| c.id == format!("stage{}FilterMorph", stage + 1))
            .expect("Filter Morph field");
        let drawings = control.drawings();
        let value = drawings.iter().find_map(|draw| match draw {
            Draw::Value { suffix, decimals, .. } => Some((suffix.as_str(), *decimals)),
            _ => None,
        });
        assert_eq!(value, Some(("", 2)), "stage {} Filter Morph shows a plain two-decimal number", stage + 1);
        assert!(!drawings.iter().any(|draw| matches!(draw, Draw::Value { suffix, .. } if suffix.contains('%'))));
    }
}

#[test]
fn pages_switch_stages_modulation_and_matrix() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let compact = loaded.ui.as_ref().expect("compact canvas");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    let page_buttons: Vec<_> =
        expanded.controls.iter().filter(|c| c.x.as_ref().is_some_and(|b| b.parameter == PAGE_ID)).collect();
    assert!(page_buttons.iter().any(|c| c.gesture == UiGesture::Set(0)));
    assert!(page_buttons.iter().any(|c| c.gesture == UiGesture::Set(1)));
    assert!(page_buttons.iter().any(|c| c.gesture == UiGesture::Set(2)));
    assert!(page_buttons.iter().any(|c| c.gesture == UiGesture::Set(3)));
    for page in 4..=6u16 {
        assert!(page_buttons.iter().any(|c| c.gesture == UiGesture::Set(page)), "matrix page {page}");
    }
    assert!(
        compact
            .controls
            .iter()
            .any(|c| c.gesture == UiGesture::Expand(3) && c.x.as_ref().is_some_and(|b| b.parameter == PAGE_ID)),
        "the compact strip opens the expanded modulation and matrix pages"
    );
    // Each stage has twelve shaper and nine filter displays, shown only on its page when its
    // type is selected.
    for stage in 0..3usize {
        let shaper_type_id = format!("stage{}ShaperType", stage + 1);
        for shaper_type in 0..crate::params::SHAPER_TYPE_NAMES.len() {
            let display = expanded
                .controls
                .iter()
                .find(|c| c.id == format!("stage{}_shaper_display_{shaper_type}", stage + 1))
                .unwrap_or_else(|| panic!("stage {} shaper display {shaper_type}", stage + 1));
            assert!(display.drawings().iter().any(|d| matches!(d, Draw::Plot { .. })));
            let condition = display.visible_when.as_ref().expect("shaper display is page and type bound");
            for page in 0..3u16 {
                for kind in 0..crate::params::SHAPER_TYPE_NAMES.len() {
                    let shown = condition.evaluate(&|id, _, _| match id {
                        PAGE_ID => f64::from(page),
                        "routing" => 3.0,
                        id if id == shaper_type_id => kind as f64,
                        _ => 0.0,
                    }) > 0.5;
                    assert_eq!(
                        shown,
                        page == stage as u16 && kind == shaper_type,
                        "stage {} shaper {shaper_type} on page {page} with type {kind}",
                        stage + 1
                    );
                }
            }
        }
        let type_id = format!("stage{}FilterType", stage + 1);
        for kind in 0..crate::params::FILTER_TYPE_NAMES.len() {
            let display = expanded
                .controls
                .iter()
                .find(|c| c.id == format!("stage{}_filter_display_{kind}", stage + 1))
                .unwrap_or_else(|| panic!("stage {} filter display {kind}", stage + 1));
            assert!(display.drawings().iter().any(|d| matches!(d, Draw::Plot { .. })));
            let condition = display.visible_when.as_ref().expect("filter display is page and type bound");
            for page in 0..3u16 {
                for filter_type in 0..crate::params::FILTER_TYPE_NAMES.len() {
                    let shown = condition.evaluate(&|id, _, _| match id {
                        PAGE_ID => f64::from(page),
                        "routing" => 3.0,
                        id if id == type_id => filter_type as f64,
                        _ => 0.0,
                    }) > 0.5;
                    assert_eq!(
                        shown,
                        page == stage as u16 && filter_type == kind,
                        "stage {} filter {kind} on page {page} with type {filter_type}",
                        stage + 1
                    );
                }
            }
        }
    }
    // Every matrix cell sits on its matrix page.
    for target in 0..crate::params::MATRIX_TARGETS {
        for source in 0..MATRIX_SOURCES {
            let param_index = param::MATRIX_START + target * MATRIX_SOURCES + source;
            let id = INFO.params.get(param_index).expect("matrix parameter").id.as_ref();
            let cell = expanded
                .controls
                .iter()
                .find(|c| c.y.as_ref().is_some_and(|b| b.parameter == id))
                .unwrap_or_else(|| panic!("matrix cell {id} missing"));
            let condition = cell.visible_when.as_ref().expect("matrix cell is page-bound");
            let expected = 4 + (target / 12) as u16;
            for page in 4..=6u16 {
                let shown = condition.evaluate(&|key, _, _| if key == PAGE_ID { f64::from(page) } else { 0.0 }) > 0.5;
                assert_eq!(shown, page == expected, "{id} on page {page}");
            }
        }
    }
}

#[test]
fn compact_and_expanded_use_purposeful_tooltips() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    for canvas in [loaded.ui.as_ref().unwrap(), loaded.expanded.as_ref().unwrap()] {
        for control in
            canvas.controls.iter().filter(|c| is_interactive(c) || matches!(c.widget, Some(Widget::Button { .. })))
        {
            assert!(!control.name.is_empty(), "{} has no name", control.id);
            assert!(!control.tooltip.is_empty(), "{} has no tooltip", control.id);
            if control.y.is_some() {
                assert!(control.tooltip.len() > control.name.len(), "{} says too little", control.id);
            }
        }
    }
}

#[test]
fn stage_tabs_follow_the_routing() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let expected: [&[(u16, &str)]; 7] = [
        &[(0, "Stage 1")],
        &[(0, "Stage 1"), (1, "Stage 2")],
        &[(0, "Stage 1"), (1, "Stage 2")],
        &[(0, "Low"), (1, "Mid"), (2, "High")],
        &[(0, "Mid"), (1, "Side")],
        &[(0, "Stage 1"), (1, "Stage 2")],
        &[(0, "Stage 1"), (1, "Stage 2")],
    ];
    for canvas in [loaded.ui.as_ref().unwrap(), loaded.expanded.as_ref().unwrap()] {
        let tabs: Vec<&CustomControl> = canvas
            .controls
            .iter()
            .filter(|c| c.id.starts_with("stage_tab_") && matches!(c.widget, Some(Widget::Button { .. })))
            .collect();
        assert!(!tabs.is_empty());
        for (routing, wanted) in expected.iter().enumerate() {
            let shown: Vec<(u16, &str)> = tabs
                .iter()
                .filter(|tab| {
                    tab.visible_when.as_ref().is_none_or(|c| {
                        c.evaluate(&|id, _, _| if id == "routing" { routing as f64 } else { 0.0 }) > 0.5
                    })
                })
                .filter_map(|tab| match (&tab.widget, &tab.gesture) {
                    (Some(Widget::Button { label, .. }), UiGesture::Set(page)) => Some((*page, label.as_str())),
                    _ => None,
                })
                .collect();
            assert_eq!(shown, *wanted, "routing {routing}");
            for page in 0..=2u16 {
                assert!(shown.iter().filter(|(p, _)| *p == page).count() <= 1, "routing {routing} page {page}");
            }
        }
        for (id, visible_when) in [
            ("lowCrossover", canvas.controls.iter().find(|c| c.id == "lowCrossover").unwrap().visible_when.as_ref()),
            ("highCrossover", canvas.controls.iter().find(|c| c.id == "highCrossover").unwrap().visible_when.as_ref()),
            (
                "routing_multiband_marks",
                canvas.controls.iter().find(|c| c.id == "routing_multiband_marks").unwrap().visible_when.as_ref(),
            ),
        ] {
            let condition = visible_when.unwrap_or_else(|| panic!("{id} has no visibility condition"));
            for routing in 0..=6u16 {
                let shown =
                    condition.evaluate(&|key, _, _| if key == "routing" { f64::from(routing) } else { 0.0 }) > 0.5;
                assert_eq!(shown, routing == 3, "{id} at routing {routing}");
            }
        }
    }
}

#[test]
fn shaper_plots_follow_the_selected_curve() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    let point = |shaper_type: usize, x: f64| -> (f32, f32) {
        let display = expanded
            .controls
            .iter()
            .find(|c| c.id == format!("stage1_shaper_display_{shaper_type}"))
            .unwrap_or_else(|| panic!("stage 1 shaper display {shaper_type}"));
        let drawings = display.drawings();
        let Some(Draw::Plot { top, bottom, y, .. }) = drawings.iter().find(|d| matches!(d, Draw::Plot { .. })) else {
            panic!("shaper display {shaper_type} has no plot");
        };
        let evaluate = |value: &UiValue, at: f64| {
            value.evaluate(&|id, normalized, _| match id {
                PLOT_X_ID => at,
                id if id == "stage1ShaperAmount" && normalized => 0.5,
                "stage1ShaperBias" => 0.0,
                _ => 0.0,
            })
        };
        let center = (evaluate(top, 0.5) + evaluate(bottom, 0.5)) * 0.5;
        (evaluate(y, x), center)
    };
    let (full_left, full_center) = point(6, 0.25);
    let (full_right, _) = point(6, 0.75);
    assert!((full_left - full_right).abs() < 0.01, "Full Wave Rectifier heights {full_left} {full_right}");
    assert!(full_left < full_center - 1.0, "Full Wave Rectifier should fold upward: {full_left} vs {full_center}");
    let (soft_left, soft_center) = point(0, 0.25);
    let (soft_right, _) = point(0, 0.75);
    assert!(
        ((soft_left - soft_center) + (soft_right - soft_center)).abs() < 0.01,
        "Soft Sine should be mirrored around {soft_center}: {soft_left}, {soft_right}"
    );
    let (half_left, half_center) = point(5, 0.25);
    assert!((half_left - half_center).abs() < 0.01, "Half Wave center line at x 0.25: {half_left} vs {half_center}");
    let (half_right, _) = point(5, 0.75);
    assert!(
        half_right < half_center - 1.0,
        "Half Wave should rise on the positive half: {half_right} vs {half_center}"
    );
}

#[test]
fn matrix_cells_show_their_value() {
    let loaded = layout().panel(&INFO).expect("Lion layout loads");
    let expanded = loaded.expanded.as_ref().expect("expanded canvas");
    for target in 0..crate::params::MATRIX_TARGETS {
        for source in 0..MATRIX_SOURCES {
            let param_index = param::MATRIX_START + target * MATRIX_SOURCES + source;
            let id = INFO.params.get(param_index).expect("matrix parameter").id.as_ref();
            let cell = expanded
                .controls
                .iter()
                .find(|c| c.y.as_ref().is_some_and(|b| b.parameter == id))
                .unwrap_or_else(|| panic!("matrix cell {id} missing"));
            let drawings = cell.drawings();
            let values: Vec<_> = drawings
                .iter()
                .filter_map(|draw| match draw {
                    Draw::Value { value, suffix, .. } => Some((value, suffix)),
                    _ => None,
                })
                .collect();
            assert_eq!(values.len(), 1, "{id} has {} value drawings", values.len());
            let (value, suffix) = values[0];
            assert_eq!(suffix, " %", "{id}");
            let shown = value.evaluate(&|key, _, _| if key == id { 0.5 } else { 0.0 });
            assert!((shown - 50.0).abs() < 1e-4, "{id} shows {shown}, not 50 % at 0.5");
        }
    }
}
