// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn sampler_mode_icons_have_distinct_geometry_and_keep_their_captions() {
    let context = egui::Context::default();
    for label in ["Sample", "Slice", "Grain"] {
        let mut output = context.run_ui(Default::default(), |ui| {
            crate::kit::theme::install(ui.ctx());
            let el = crate::kit::element::BUTTON.enter();
            paint_sample_mode(
                ui.painter(),
                &el,
                Rect::from_min_size(Pos2::new(10., 10.), Vec2::new(60., 46.)),
                label,
                true,
                crate::kit::skin::State::Normal,
                widget_palette(),
            );
        });
        output.textures_delta.clear();
        assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == label)));
        match label {
            // A wave between two bars, a strip cut in three, scattered grains.
            "Sample" => {
                assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Path(p) if p.points.len() == 25)));
                assert_eq!(
                    output.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::LineSegment { .. })).count(),
                    2
                );
            }
            "Slice" => assert!(output.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::Rect(_))).count() >= 3),
            _ => assert_eq!(output.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::Circle(_))).count(), 7),
        }
    }
}

#[test]
fn sample_zoom_keeps_the_source_point_under_the_pointer() {
    let field = Rect::from_min_size(Pos2::new(70., 24.), Vec2::new(832., 110.));
    let view = SampleView { start: 0.2, span: 0.5 };
    let anchor = field.left() + field.width() * 0.7;
    let zoomed = view.zoomed(anchor, 2., field, 48000);
    assert!((view.point(anchor, field) - zoomed.point(anchor, field)).abs() < 1e-7);
    assert_eq!(zoomed.span, 0.25);
    assert_eq!(zoomed.zoomed(anchor, 0., field, 48000), zoomed);
    assert_eq!(zoomed.zoomed(anchor, f32::NAN, field, 48000), zoomed);
}

#[test]
fn sample_pan_and_zoom_stay_inside_the_file() {
    let field = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 110.));
    let view = SampleView { start: 0.25, span: 0.5 };
    assert_eq!(view.panned(1e6, field).start, 0.);
    assert_eq!(view.panned(-1e6, field).start, 0.5);
    assert_eq!(view.zoomed(400., 0.01, field, 48000), SampleView::default());
    assert_eq!(view.zoomed(400., 1e9, field, 1), SampleView::default());
}

#[test]
fn a_device_control_is_drawn_and_clicked_where_the_sdk_lays_it_out() {
    // A theme no longer places a device's controls (#1453): they keep the SDK's layout until #1009.
    let canvas = Arc::new(DeviceUi {
        size: [240.0, 120.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "enabled".into(),
            name: "Enabled".into(),
            tooltip: String::new(),
            bounds: [20.0, 20.0, 40.0, 20.0],
            widget: Some(Widget::Button { label: "On".into(), off_label: None, indicator: false }),
            visible_when: None,
            gesture: UiGesture::Toggle,
            x: None,
            y: Some(UiBinding::new("enabled")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let parameters = [GraphParameter { value: 0.0, ..parameter("enabled", false) }];
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 120.0)),
            &canvas,
            &crate::detail::device_widgets::PanelState::none(),
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut Vec::new(),
        )
    });
    output.textures_delta.clear();
    let expected = Rect::from_min_size(egui::pos2(20.0, 20.0), Vec2::new(40.0, 20.0));
    assert!(
        output.shapes.iter().any(
            |shape| matches!(&shape.shape, egui::Shape::Rect(rect) if rect.rect == expected && rect.brush.is_some())
        )
    );
    assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == "On" && expected.contains(text.pos))));
    let actions = click(&canvas, &parameters, expected.center());
    assert!(actions.iter().any(|action| action.id == "device.setParam" && action.params["param"] == "enabled"));
    assert!(click(&canvas, &parameters, egui::pos2(120.0, 70.0)).is_empty());
}

/// Two identical buttons, the second inactive while `mode` reads 0 (`active_when`).
fn active_and_inactive_buttons() -> Arc<DeviceUi> {
    let button = |id: &str, x: f32| CustomControl {
        active_when: None,
        id: id.into(),
        name: id.into(),
        tooltip: "Turns it on".into(),
        bounds: [x, 20.0, 40.0, 20.0],
        widget: Some(Widget::Button { label: "On".into(), off_label: None, indicator: false }),
        visible_when: None,
        gesture: UiGesture::Toggle,
        x: None,
        y: Some(UiBinding::new(id)),
        drawing: Vec::new(),
    };
    let rule = ActiveWhen::new(UiValue::parameter("mode", false).equals(1.0), "Mode B only");
    Arc::new(DeviceUi {
        size: [240.0, 120.0],
        controls: vec![button("live", 20.0), CustomControl { active_when: Some(rule), ..button("dimmed", 120.0) }],
        ..Default::default()
    })
}

#[test]
fn an_inactive_control_is_drawn_dimmed_says_why_and_still_takes_edits() {
    let canvas = active_and_inactive_buttons();
    let parameters = [
        GraphParameter { value: 0.0, ..parameter("live", false) },
        GraphParameter { value: 0.0, ..parameter("dimmed", false) },
        GraphParameter { value: 0.0, max: 2.0, ..parameter("mode", false) },
    ];
    let fills = |parameters: &[GraphParameter]| {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(240.0, 120.0)),
                &canvas,
                &crate::detail::device_widgets::PanelState::none(),
                parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            )
        });
        output.textures_delta.clear();
        let fill = |x: f32| {
            let face = Rect::from_min_size(egui::pos2(x, 20.0), Vec2::new(40.0, 20.0));
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.rect == face && rect.fill.a() > 0 => Some(rect.fill),
                    _ => None,
                })
                .unwrap()
        };
        (fill(20.0), fill(120.0))
    };
    let (live, dimmed) = fills(&parameters);
    let expected = (f32::from(live.a()) * INACTIVE_OPACITY).round();
    assert!((f32::from(dimmed.a()) - expected).abs() <= 1.0, "dimmed {dimmed:?}, live {live:?}");
    // While its rule holds, it is drawn like any other control.
    let mut active = parameters.clone();
    active[2].value = 1.0;
    let (live, undimmed) = fills(&active);
    assert_eq!(live, undimmed);
    // Dimming is presentation: a click still edits its parameter.
    let actions = click(&canvas, &parameters, egui::pos2(140.0, 30.0));
    assert!(actions.iter().any(|action| action.id == "device.setParam" && action.params["param"] == "dimmed"));
    assert_eq!(
        inactive_tooltip("Turns it on", Some("Mode B only")),
        "Turns it on
Inactive: Mode B only"
    );
    assert_eq!(inactive_tooltip("", Some("Mode B only")), "Inactive: Mode B only");
    assert_eq!(inactive_tooltip("Turns it on", None), "Turns it on");
}

/// A mapped dial keeps its base value and control while the secondary modulation indicator
/// shows the live effective value; clamping shows at the bound.
#[test]
fn a_mapped_dial_shows_its_live_value_beside_its_base() {
    let panel = suhina_device_registry::panel("subtractive").expect("subtractive panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let render = |base: f64, effective: Option<f64>, clamped: u8| {
        let mut parameters: Vec<_> = panel
            .parameters
            .iter()
            .map(|p| GraphParameter::new(p, if p.id == "osc1_shape" { base } else { p.default }))
            .collect();
        if let Some(effective) = effective
            && let Some(parameter) = parameters.iter_mut().find(|p| p.id == "osc1_shape")
        {
            parameter.modulation = Some(crate::detail::detail_view::ParamModulation {
                effective,
                delta: effective - base,
                normalized_delta: effective - base,
                clamped,
            });
        }
        let modulated = [crate::detail::detail_view::ModulatedParamBox {
            param: "osc1_shape".into(),
            monitor_index: None,
            source: crate::detail::detail_view::DeviceAt::at(0),
            source_name: "LFO".into(),
            slot: 1,
            bipolar: true,
            min_bound: 0.0,
            max_bound: 1.0,
            effective,
            clamped,
        }];
        let state = crate::detail::device_widgets::PanelState {
            device: suhina_engine::model::DeviceId::NONE,
            name: "Subtractive".into(),
            enabled: true,
            file: "",
            lists: None,
            mapping: None,
            modulated: &modulated,
            lfo_slots: &[],
            builtin: Some("subtractive"),
            expanded: false,
        };
        let context = egui::Context::default();
        let mut output = context.run_ui(Default::default(), |ui| {
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(1080.0, 168.0)),
                &canvas,
                &state,
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        let mut texts = Vec::new();
        let mut shapes = Vec::new();
        fn collect(shape: &egui::Shape, texts: &mut Vec<String>, shapes: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.job.text.clone()),
                egui::Shape::LineSegment { points, .. } => shapes.push(format!("{points:?}")),
                egui::Shape::Path(path) => shapes.push(format!("{:?}", path.points)),
                egui::Shape::Circle(circle) => shapes.push(format!("{:?}", circle.center)),
                egui::Shape::Vec(many) => many.iter().for_each(|s| collect(s, texts, shapes)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, &mut texts, &mut shapes);
        }
        (texts, shapes)
    };
    let (base_texts, base_shapes) = render(0.25, Some(0.25), 0);
    let (live_texts, live_shapes) = render(0.25, Some(0.75), 0);
    assert!(base_texts.iter().any(|text| text.contains("25")), "base readout stays: {base_texts:?}");
    let base_only =
        |texts: &[String]| -> Vec<String> { texts.iter().filter(|text| !text.starts_with("live ")).cloned().collect() };
    assert_eq!(base_only(&base_texts), base_only(&live_texts), "live feedback never overwrites base text");
    assert!(base_texts.iter().any(|text| text.contains("live 0.25")), "live readout starts at base: {base_texts:?}");
    assert!(live_texts.iter().any(|text| text.contains("live 0.75")), "live readout tracks effective value");
    assert_ne!(base_shapes, live_shapes, "the secondary modulation indicator sweeps");
    let (clamped_texts, clamped_shapes) = render(0.25, Some(1.0), 2);
    let (low_texts, low_shapes) = render(0.25, Some(0.0), 1);
    let (_, in_bounds_shapes) = render(0.25, Some(0.99), 0);
    assert!(
        clamped_texts.iter().any(|text| text.starts_with("live 1") && text.ends_with("max")),
        "max clamp is shown: {clamped_texts:?}"
    );
    assert!(
        low_texts.iter().any(|text| text.starts_with("live 0") && text.ends_with("min")),
        "min clamp is shown: {low_texts:?}"
    );
    assert_ne!(clamped_shapes, in_bounds_shapes, "max clamping draws distinctly");
    assert_ne!(low_shapes, in_bounds_shapes, "min clamping draws distinctly");
    assert_ne!(clamped_shapes, low_shapes, "min and max bounds are separate cues");
}

/// Live modulation moves the Subtractive graphs that depend on a parameter (Shape's oscillator
/// and mix scopes here) while the base control value and readout stay anchored.
#[test]
fn a_mapped_shape_moves_the_subtractive_graphs_with_its_live_value() {
    let panel = suhina_device_registry::panel("subtractive").expect("subtractive panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let render = |effective: Option<f64>| {
        let mut parameters: Vec<_> = panel
            .parameters
            .iter()
            .map(|p| GraphParameter::new(p, if p.id == "osc1_shape" { 0.25 } else { p.default }))
            .collect();
        if let Some(effective) = effective
            && let Some(shape) = parameters.iter_mut().find(|p| p.id == "osc1_shape")
        {
            shape.modulation = Some(crate::detail::detail_view::ParamModulation {
                effective,
                delta: effective - 0.25,
                normalized_delta: effective - 0.25,
                clamped: 0,
            });
        }
        let modulated = [crate::detail::detail_view::ModulatedParamBox {
            param: "osc1_shape".into(),
            monitor_index: None,
            source: crate::detail::detail_view::DeviceAt::at(0),
            source_name: "LFO".into(),
            slot: 1,
            bipolar: true,
            min_bound: 0.0,
            max_bound: 1.0,
            effective,
            clamped: 0,
        }];
        let state = crate::detail::device_widgets::PanelState {
            device: suhina_engine::model::DeviceId::NONE,
            name: "Subtractive".into(),
            enabled: true,
            file: "",
            lists: None,
            mapping: None,
            modulated: &modulated,
            lfo_slots: &[],
            builtin: Some("subtractive"),
            expanded: false,
        };
        let context = egui::Context::default();
        let mut output = context.run_ui(Default::default(), |ui| {
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(1080.0, 168.0)),
                &canvas,
                &state,
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt::at(1),
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        let mut textures = Vec::new();
        let mut base_texts = Vec::new();
        fn collect(shape: &egui::Shape, traces: &mut Vec<Vec<Pos2>>, texts: &mut Vec<String>) {
            match shape {
                egui::Shape::Path(path) if path.points.len() == 161 => traces.push(path.points.clone()),
                egui::Shape::Text(text) => texts.push(text.galley.job.text.clone()),
                egui::Shape::Vec(many) => many.iter().for_each(|shape| collect(shape, traces, texts)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, &mut textures, &mut base_texts);
        }
        let base_texts: Vec<String> = base_texts.into_iter().filter(|t| !t.starts_with("live ")).collect();
        (textures, base_texts)
    };
    let (base_traces, base_text) = render(None);
    let (low_traces, low_text) = render(Some(0.1));
    let (high_traces, high_text) = render(Some(0.9));
    assert!(!base_traces.is_empty(), "the Subtractive scopes draw waveform traces");
    assert_ne!(low_traces, base_traces, "the Shape graph moves with the live effective value");
    assert_ne!(high_traces, low_traces, "the Shape graph sweeps between live values");
    assert_eq!(base_text, low_text, "the base readout stays anchored while the graph moves");
    assert_eq!(base_text, high_text);
}

/// Live effective values also drive Subtractive's filter response graph, not only the oscillator
/// waveform scopes.
#[test]
fn a_mapped_filter_frequency_moves_the_subtractive_response_graph() {
    let panel = suhina_device_registry::panel("subtractive").expect("subtractive panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let trace = |effective: Option<f64>| {
        let mut parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
        if let Some(effective) = effective
            && let Some(cutoff) = parameters.iter_mut().find(|p| p.id == "filter_freq")
        {
            cutoff.modulation = Some(crate::detail::detail_view::ParamModulation {
                effective,
                delta: effective - cutoff.value,
                normalized_delta: cutoff.shape().to_normalized(effective) - cutoff.shape().to_normalized(cutoff.value),
                clamped: 0,
            });
        }
        let context = egui::Context::default();
        let mut output = context.run_ui(Default::default(), |ui| {
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(1080.0, 168.0)),
                &canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt::at(0),
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        let mut trace = None;
        fn collect(shape: &egui::Shape, trace: &mut Option<Vec<Pos2>>) {
            match shape {
                egui::Shape::Path(path) if path.points.len() == 129 => *trace = Some(path.points.clone()),
                egui::Shape::Vec(many) => many.iter().for_each(|shape| collect(shape, trace)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, &mut trace);
        }
        trace.expect("the filter response graph draws 129 points")
    };
    let base = trace(None);
    let low = trace(Some(120.0));
    let high = trace(Some(16_000.0));
    assert_ne!(low, base, "the filter graph follows a lower live cutoff");
    assert_ne!(high, base, "the filter graph follows a higher live cutoff");
    assert_ne!(low, high);
}

/// A tall dial like Subtractive's Filter Freq gets the curved live-value arc around it, not only
/// the live text and delta bar that the old near-square bounds heuristic allowed.
#[test]
fn a_mapped_tall_filter_frequency_dial_draws_the_curved_live_arc() {
    let panel = suhina_device_registry::panel("subtractive").expect("subtractive panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let mut parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    if let Some(cutoff) = parameters.iter_mut().find(|p| p.id == "filter_freq") {
        cutoff.modulation = Some(crate::detail::detail_view::ParamModulation {
            effective: 120.0,
            delta: 120.0 - cutoff.value,
            normalized_delta: cutoff.shape().to_normalized(120.0) - cutoff.shape().to_normalized(cutoff.value),
            clamped: 0,
        });
    }
    let modulated = [crate::detail::detail_view::ModulatedParamBox {
        param: "filter_freq".into(),
        monitor_index: None,
        source: crate::detail::detail_view::DeviceAt::at(0),
        source_name: "LFO".into(),
        slot: 1,
        bipolar: true,
        min_bound: 20.0,
        max_bound: 20_000.0,
        effective: Some(120.0),
        clamped: 0,
    }];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Subtractive".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("subtractive"),
        expanded: false,
    };
    let context = egui::Context::default();
    let mut output = context.run_ui(Default::default(), |ui| {
        crate::kit::theme::install(ui.ctx());
        let _frame = crate::kit::native_css::frame(ui);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(1080.0, 168.0)),
            &canvas,
            &state,
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt::at(1),
            &mut Vec::new(),
        );
    });
    output.textures_delta.clear();
    let mut arcs = Vec::new();
    fn collect(shape: &egui::Shape, arcs: &mut Vec<Vec<Pos2>>) {
        match shape {
            egui::Shape::Path(path) if path.points.len() == 21 => arcs.push(path.points.clone()),
            egui::Shape::Vec(many) => many.iter().for_each(|shape| collect(shape, arcs)),
            _ => {}
        }
    }
    for shape in &output.shapes {
        collect(&shape.shape, &mut arcs);
    }
    let dial = Rect::from_min_max(Pos2::new(430.0, 34.0), Pos2::new(474.0, 130.0));
    let arc = arcs.iter().find(|points| points.iter().all(|p| dial.contains(*p)));
    assert!(
        arc.is_some_and(|points| points.len() == 21),
        "Filter Freq's tall dial gets the curved live-value arc: {arcs:?}"
    );
}

/// A parameter driven by an LFO shows a theme-accent dot at its control's corner.
#[test]
fn a_mapped_parameter_shows_a_theme_accent_dot() {
    let canvas = Arc::new(DeviceUi {
        size: [120.0, 80.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "gain".into(),
            name: "Gain".into(),
            tooltip: String::new(),
            bounds: [10.0, 10.0, 60.0, 60.0],
            widget: Some(Widget::Knob { label: "Gain".into() }),
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("gain")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let parameters = [parameter("gain", false)];
    let modulated = [crate::detail::detail_view::ModulatedParamBox {
        param: "gain".into(),
        monitor_index: None,
        source: crate::detail::detail_view::DeviceAt::at(0),
        source_name: "LFO".into(),
        slot: 1,
        bipolar: true,
        min_bound: 0.0,
        max_bound: 1.0,
        effective: None,
        clamped: 0,
    }];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Utility".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("utility"),
        expanded: false,
    };
    let context = egui::Context::default();
    let mut output = context.run_ui(Default::default(), |ui| {
        crate::kit::theme::install(ui.ctx());
        let _frame = crate::kit::native_css::frame(ui);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, 80.0)),
            &canvas,
            &state,
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut Vec::new(),
        );
    });
    output.textures_delta.clear();
    let accent = crate::kit::theme::studio("accent");
    let dot = output.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Circle(circle)
            if circle.fill == accent
                && (circle.center - Pos2::new(65.0, 15.0)).length() < 1.0
                && (circle.radius - 3.0).abs() < 0.01)
    });
    assert!(dot, "the accent dot sits at the mapped control's corner");
}

#[test]
fn sdk_knob_and_button_use_theme_svg_without_changing_parameter_commands() {
    let control = |id: &str, widget: Widget, x: f32, gesture| CustomControl {
        active_when: None,
        id: id.into(),
        name: id.into(),
        tooltip: String::new(),
        bounds: [x, 0.0, 40.0, 40.0],
        widget: Some(widget),
        visible_when: None,
        gesture,
        x: None,
        y: Some(UiBinding::new(id)),
        drawing: Vec::new(),
    };
    let canvas = Arc::new(DeviceUi {
        size: [100.0, 60.0],
        controls: vec![
            control("amount", Widget::Knob { label: "Amount".into() }, 0.0, UiGesture::Drag),
            control(
                "enabled",
                Widget::Button { label: "On".into(), off_label: None, indicator: false },
                50.0,
                UiGesture::Toggle,
            ),
        ],
        ..Default::default()
    });
    let parameters = [parameter("amount", false), parameter("enabled", false)];
    let svg = |fill: &str| {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\"><rect width=\"20\" height=\"20\" fill=\"{fill}\"/></svg>"
        )
    };
    let skin = crate::kit::skin::Skin {
        assets: [("knob.body".into(), svg("#12AB34")), ("button".into(), svg("#AB1234"))].into(),
        css: Some(Arc::from(
            "device-panel knob { color:rgb(120 40 180); font-size:17px; } device-panel button {background:linear-gradient(90deg,red,blue);border-radius:6px;}",
        )),
        ..Default::default()
    };
    crate::kit::skin::configure(&skin);
    let ctx = egui::Context::default();
    let mut actions = Vec::new();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let _frame = crate::kit::native_css::frame(ui);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 60.0)),
            &canvas,
            &crate::detail::device_widgets::PanelState::none(),
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut actions,
        )
    });
    let colors: Vec<_> = output
        .textures_delta
        .set
        .values()
        .flat_map(|d| d.iter())
        .flat_map(|delta| match &delta.image {
            egui::ImageData::Color(image) => image.pixels().iter().copied(),
        })
        .collect();
    assert!(colors.contains(&Color32::from_rgb(0x12, 0xAB, 0x34)));
    assert!(colors.contains(&Color32::from_rgb(0xAB, 0x12, 0x34)));
    let button = Rect::from_min_size(Pos2::new(50.0, 0.0), Vec2::splat(40.0));
    assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Rect(rect) if rect.rect == button && rect.brush.is_some() && rect.corner_radius.nw == 6)));
    assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Mesh(mesh) if mesh.calc_bounds() == button && mesh.vertices.len() > 4)));
    assert!(actions.is_empty(), "painting artwork must not edit parameters");
    let label = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == "Amount" => text.galley.job.sections.first(),
            _ => None,
        })
        .unwrap();
    assert_eq!(label.format.font_id.size, 17.0);
    assert_eq!(label.format.color, Color32::from_rgb(120, 40, 180));
    output.textures_delta.clear();
    let actions = click(&canvas, &parameters, Pos2::new(70.0, 20.0));
    assert!(actions.iter().any(|action| action.id == "device.setParam" && action.params["param"] == "enabled"));
    crate::kit::skin::configure(&crate::kit::skin::Skin::default());
}
/// A dial's pointer over the device's own dark face stays readable when the theme's text is dark
/// too (a light theme): it takes the ink that reads on the face, not the theme's text color.
#[test]
fn a_dials_pointer_reads_on_the_devices_own_face_whatever_the_themes_text() {
    let face = suhina_device_sdk::ui::ImageAsset::from_bytes(
        "face",
        include_bytes!("../../../../devices/nam-amp-modeler/panel/knob.png"),
    )
    .unwrap();
    let (pixels, size) = face.decode_rgba().unwrap();
    let fill = face_color(&pixels, size).unwrap();
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 52.0],
        assets: vec![face],
        controls: vec![CustomControl {
            active_when: None,
            id: "gain".into(),
            name: "gain".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 60.0, 52.0],
            widget: Some(Widget::Dial {
                label: String::new(),
                decimals: 1,
                format: Default::default(),
                image: Some("face".into()),
                readout: None,
            }),
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("gain")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let parameters = [parameter("gain", false)];
    let pointer = |text: Color32| {
        let ctx = egui::Context::default();
        // The sheet's variables: the canvas's text color reads `--text-primary`, a knob's own
        // `color` `--text-hint` (base.css), which the dial's line takes.
        crate::kit::theme::use_colors(
            &ctx,
            &[("text-primary".to_owned(), text), ("text-hint".to_owned(), text)].into(),
        );
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(60.0, 52.0)),
                &canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            )
        });
        crate::kit::theme::use_colors(&ctx, &crate::kit::theme::Colors::new());
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::LineSegment { stroke, .. } => Some(stroke.color),
                _ => None,
            })
            .expect("the pointer is drawn")
    };
    for text in [Color32::from_rgb(20, 20, 24), Color32::from_rgb(236, 232, 225)] {
        let ink = pointer(text);
        let contrast = crate::kit::theme::text_contrast(ink, fill);
        assert!(contrast >= 3.0, "with text {text:?} the pointer is {ink:?} on {fill:?}, contrast {contrast}");
    }
}

/// A face's color is the mean of the opaque pixels in its middle; the transparent corners and the
/// rim do not count.
#[test]
fn a_faces_color_is_its_middles_opaque_mean() {
    // 8 × 8: a white rim, a red middle out to 62% of the half-size (a radius of 2.48).
    let mut pixels = vec![255u8; 8 * 8 * 4];
    for (i, px) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % 8) as f32 + 0.5 - 4.0, (i / 8) as f32 + 0.5 - 4.0);
        if x * x + y * y <= 2.48 * 2.48 {
            *px = [200, 10, 10, 255];
        }
    }
    assert_eq!(face_color(&pixels, [8, 8]), Some(Color32::from_rgb(200, 10, 10)));
    assert_eq!(face_color(&[0; 16 * 4], [4, 4]), None, "a transparent image has no face color");
}

/// A token drawing in a translucent theme color keeps the theme's alpha, times its own (#1235).
#[test]
fn a_translucent_theme_color_in_a_token_drawing_keeps_its_alpha() {
    let canvas = Arc::new(DeviceUi {
        size: [100.0, 60.0],
        layers: vec![
            Draw::rect([0.0, 0.0, 40.0, 20.0], [3, 1, 4, 255]),
            Draw::rect([0.0, 30.0, 40.0, 20.0], [3, 1, 4, 128]),
        ],
        ..Default::default()
    });
    let ctx = egui::Context::default();
    let faint = Color32::from_rgba_unmultiplied(255, 255, 255, 0x14);
    crate::kit::theme::use_colors(&ctx, &[("border".to_owned(), faint)].into());
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        // The canvas reads its colors from the sheet, whose variables the color map sets.
        let _frame = crate::kit::native_css::frame(ui);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 60.0)),
            &canvas,
            &crate::detail::device_widgets::PanelState::none(),
            &[],
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut Vec::new(),
        )
    });
    crate::kit::theme::use_colors(&ctx, &crate::kit::theme::Colors::new());
    output.textures_delta.clear();
    let fill = |at: Rect| {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.rect == at => Some(rect.fill),
            _ => None,
        })
    };
    let whole = fill(Rect::from_min_size(Pos2::ZERO, Vec2::new(40.0, 20.0)));
    assert_eq!(whole, Some(faint), "the drawing's full alpha keeps the theme's");
    let half = fill(Rect::from_min_size(Pos2::new(0.0, 30.0), Vec2::new(40.0, 20.0)));
    assert_eq!(half, Some(Color32::from_rgba_unmultiplied(255, 255, 255, 10)), "half of the theme's alpha");
}
/// A translucent token keeps its exact RGB until the drawing's alpha is applied: rounding it
/// through a premultiplied color first would tint a faint dark color.
#[test]
fn a_token_takes_the_drawings_alpha_without_rounding_its_color_twice() {
    assert_eq!(with_alpha([7, 0, 0, 0x14], 128), Color32::from_rgba_unmultiplied(7, 0, 0, 10));
    assert_eq!(with_alpha([200, 100, 50, 255], 255), Color32::from_rgb(200, 100, 50));
}
#[test]
fn sample_markers_have_one_solid_color_without_an_outline() {
    let context = egui::Context::default();
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        sample_marker(&ui.ctx().layer_painter(egui::LayerId::background()), 20., 10., 80., marker_color());
    });
    let strokes: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::LineSegment { stroke, .. } => Some(*stroke),
            _ => None,
        })
        .collect();
    assert_eq!(strokes, vec![Stroke::new(2., marker_color())]);
    output.textures_delta.clear();
}

#[test]
fn waveform_zoom_reads_only_the_visible_end_of_a_long_source() {
    let mut samples = vec![0.; 200000];
    samples[199998] = 0.75;
    samples[199999] = -0.5;
    let audio = suhina_engine::AudioData { sample_rate: 48000, channels: 2, samples };
    let peaks = visible_sample_peaks(&audio, (99999, 100001));
    assert_eq!(peaks.len(), 1024);
    assert!(peaks.iter().all(|v| *v == 0.75));
    assert!(visible_sample_peaks(&audio, (100000, 100000)).iter().all(|v| *v == 0.));
}

#[test]
fn invalid_device_graphs_are_cached_without_retaining_input_bytes() {
    GRAPHS.with(|cache| cache.borrow_mut().clear());
    assert!(graph(b"{invalid graph}").is_none());
    GRAPHS.with(|cache| assert_eq!(cache.borrow().len(), 1));
    assert!(graph(b"{invalid graph}").is_none());
    GRAPHS.with(|cache| assert_eq!(cache.borrow().len(), 1));
    for i in 0..100 {
        assert!(graph(format!("invalid {i}").as_bytes()).is_none());
    }
    GRAPHS.with(|cache| assert!(cache.borrow().len() <= 64));
}

#[test]
fn sample_waveform_draws_a_line_for_each_active_voice() {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        crate::kit::theme::install(ui.ctx());
        let _frame = crate::kit::native_css::frame(ui);
        let mut positions = [None::<f32>; 32];
        positions[0] = Some(0.2);
        positions[7] = Some(0.7);
        ui.ctx().data_mut(|d| d.insert_temp(sample_source_id(TrackId(1), 0).with("position"), positions));
        sample_waveform(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(550., 180.)),
            &[],
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            0,
            &[],
            serde_json::json!(0),
            &mut Vec::new(),
            false,
            None,
            None,
        );
    });
    output.textures_delta.clear();
    let heads = output
        .shapes
        .iter()
        .filter(|s| {
            matches!(&s.shape,
                egui::Shape::LineSegment { points, stroke } if *stroke == Stroke::new(1., crate::kit::theme::studio("text-primary"))
                    && points[0].x == points[1].x && points[0].y == 4.
            )
        })
        .count();
    assert_eq!(heads, 2);
}

#[test]
fn the_device_widgets_show_state_and_dispatch_their_commands() {
    use egui_kittest::kittest::Queryable;
    let lists = crate::detail::device_widgets::Lists {
        models: vec![crate::detail::device_widgets::Set {
            name: "Test amp".into(),
            files: vec![("p/Test amp/a.nam".into(), "A model".into()), ("p/Test amp/b.nam".into(), "B model".into())],
        }],
        irs: vec![],
        names: std::collections::HashMap::from([("bad.nam".into(), "Bad amp".into())]),
        notes: std::collections::HashMap::from([("bad.nam".into(), "not a NAM model".into())]),
        ..crate::detail::device_widgets::Lists::default()
    };
    fn state_of<'a>(
        lists: &'a crate::detail::device_widgets::Lists,
        enabled: bool,
        file: &'a str,
    ) -> crate::detail::device_widgets::PanelState<'a> {
        crate::detail::device_widgets::PanelState {
            device: suhina_engine::model::DeviceId::NONE,
            name: "NAM Amp Modeler".into(),
            enabled,
            file,
            lists: Some(lists),
            mapping: None,
            modulated: &[],
            lfo_slots: &[],
            builtin: None,
            expanded: false,
        }
    }
    let control = |id: &str, bounds: [f32; 4], widget| CustomControl {
        active_when: None,
        id: id.into(),
        name: id.to_owned(),
        tooltip: String::new(),
        bounds,
        widget: Some(widget),
        gesture: UiGesture::Drag,
        x: None,
        y: None,
        drawing: vec![],
        visible_when: None,
    };
    let canvas = Arc::new(DeviceUi {
        size: [428., 168.],
        accent_on: true,
        controls: vec![
            control("switch", [0., 24., 48., 22.], Widget::DeviceSwitch),
            control("pack", [0., 0., 384., 22.], Widget::DeviceFiles { part: FileRowPart::Pack, what: "model".into() }),
            control(
                "file",
                [0., 146., 384., 22.],
                Widget::DeviceFiles { part: FileRowPart::File, what: "model".into() },
            ),
            control("note", [0., 136., 422., 10.], Widget::DeviceNote),
        ],
        ..Default::default()
    });
    // The drawn canvas, with its state its widgets read: the device's shown name, whether it
    // runs, the file it is set and, behind them, the folders' lists.
    let draw = |ui: &mut egui::Ui, state: &mut (Vec<Action>, bool, String, &crate::detail::device_widgets::Lists)| {
        crate::kit::theme::install(ui.ctx());
        let panel_state = state_of(state.3, state.1, &state.2);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(428., 168.)),
            &canvas,
            &panel_state,
            &[],
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut state.0,
        );
    };
    let harness = |actions: Vec<Action>, enabled: bool, file: String| {
        egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .with_size(Vec2::new(428., 168.))
            .build_ui_state(draw, (actions, enabled, file, &lists))
    };
    // The switch names itself by the device's state: a bigger copy of the header's square.
    let mut running = harness(Vec::new(), true, String::new());
    running.run_steps(4);
    assert!(running.query_by_label("Amp Modeler: device on").is_some());
    running.state_mut().1 = false;
    running.run();
    assert!(running.query_by_label("Amp Modeler: device off").is_some());
    running.state_mut().1 = true;
    running.run();
    assert!(running.query_by_label("Amp Modeler: device on").is_some());
    // A click on it asks for `device.setEnabled` for the whole device. The canvas helper
    // runs without state, which is the default: on, so the click asks for off.
    let actions = click(&canvas, &[], Pos2::new(24., 35.));
    assert!(
        actions.iter().any(|action| action.id == "device.setEnabled"
            && action.params.get("enabled") == Some(&serde_json::json!(false))),
        "the switch's click asked for the device, got {actions:?}"
    );

    // Without a device file the file dropdown shows its choose text and the note nothing;
    // a fault the modeler read names itself on the note row, and a file that moved does too.
    let note_tensors = |file: &str| {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::kit::theme::install(ui.ctx());
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(428., 168.)),
                &canvas,
                &state_of(&lists, true, file),
                &[],
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(note_tensors("").iter().all(|text| text != "not"), "no file, no note");
    assert!(
        note_tensors("bad.nam").iter().any(|text| text.contains("not a NAM model")),
        "the fault the modeler read is the note"
    );
    assert!(
        note_tensors("missing.nam").iter().any(|text| text.contains("Model missing: missing.nam")),
        "a file the folders do not know reads as lost, and the note says so"
    );

    // The pack row's choice loads the pack's first file — here from a file not in any pack;
    // then the file dropdown, now inside the pack, lists its files and one runs a step to it.
    let mut chooser = harness(Vec::new(), true, "bad.nam".into());
    chooser.run_steps(2);
    chooser.get_by_label("Amp Modeler: pack").click();
    chooser.run();
    assert!(
        chooser.query_by_label_contains("Amp Modeler: pack: Test amp").is_some(),
        "the folder's packs are under the pack dropdown"
    );
    chooser.get_by_label_contains("Amp Modeler: pack: Test amp").click();
    chooser.run();
    // The panel's choice applies through the command; what the app would keep, the test
    // keeps here, and the file dropdown now lists the pack's files.
    chooser.state_mut().2 = "p/Test amp/a.nam".into();
    chooser.run();
    chooser.get_by_label("Amp Modeler: model file").click();
    chooser.run();
    assert!(
        chooser.query_by_label_contains("Amp Modeler: model file: B model").is_some(),
        "the pack's files are under the file dropdown"
    );
    chooser.get_by_label_contains("Amp Modeler: model file: B model").click();
    chooser.run();
    let actions = &chooser.state().0;
    let paths: Vec<&str> = actions
        .iter()
        .filter(|action| action.id == "device.setNamFile")
        .filter_map(|a| a.params.get("path").and_then(|p| p.as_str()))
        .collect();
    assert_eq!(paths, ["p/Test amp/a.nam", "p/Test amp/b.nam"], "a pack's first file, then a step to a neighbour");
    assert_eq!(actions.len(), 2, "one undo step per choice, not more: {actions:?}");
}

#[test]
fn a_folder_and_its_file_read_apart_and_the_folder_carries_the_artwork() {
    // Issue #1289: the folder picker and the file list must read apart even when the file's
    // name shares its folder's: the folder picker names the folder (with the folder's
    // artwork before it), the file list the loaded file's own name, and the arrows step the
    // files of the chosen folder.
    use egui_kittest::kittest::Queryable;
    let lists = crate::detail::device_widgets::Lists {
        models: vec![],
        irs: vec![crate::detail::device_widgets::Set {
            name: "Testi".into(),
            files: vec![
                ("p/Testi/Testi cab.wav".into(), "Testi cab".into()),
                ("p/Testi/K III bright.wav".into(), "K III bright".into()),
            ],
        }],
        names: std::collections::HashMap::new(),
        notes: std::collections::HashMap::new(),
        ..crate::detail::device_widgets::Lists::default()
    };
    fn state_of<'a>(
        lists: &'a crate::detail::device_widgets::Lists,
        file: &'a str,
    ) -> crate::detail::device_widgets::PanelState<'a> {
        crate::detail::device_widgets::PanelState {
            device: suhina_engine::model::DeviceId::NONE,
            name: "NAM Cab Loader".into(),
            enabled: true,
            file,
            lists: Some(lists),
            mapping: None,
            modulated: &[],
            lfo_slots: &[],
            builtin: None,
            expanded: false,
        }
    }
    let control = |id: &str, bounds: [f32; 4], widget| CustomControl {
        active_when: None,
        id: id.into(),
        name: id.to_owned(),
        tooltip: String::new(),
        bounds,
        widget: Some(widget),
        gesture: UiGesture::Drag,
        x: None,
        y: None,
        drawing: vec![],
        visible_when: None,
    };
    let canvas = Arc::new(DeviceUi {
        size: [428., 168.],
        accent_on: true,
        controls: vec![
            control("pack", [0., 0., 384., 22.], Widget::DeviceFiles { part: FileRowPart::Pack, what: "cab".into() }),
            control(
                "next-pack",
                [384., 0., 22., 22.],
                Widget::DeviceFiles { part: FileRowPart::NextPack, what: "cab".into() },
            ),
            control("file", [0., 146., 384., 22.], Widget::DeviceFiles { part: FileRowPart::File, what: "cab".into() }),
            control(
                "prev-file",
                [384., 146., 22., 22.],
                Widget::DeviceFiles { part: FileRowPart::PreviousFile, what: "cab".into() },
            ),
            control(
                "next-file",
                [384., 124., 22., 22.],
                Widget::DeviceFiles { part: FileRowPart::NextFile, what: "cab".into() },
            ),
        ],
        ..Default::default()
    });
    let draw = |ui: &mut egui::Ui, state: &mut (Vec<Action>, String, &crate::detail::device_widgets::Lists)| {
        crate::kit::theme::install(ui.ctx());
        crate::detail::device_canvas::show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(428., 168.)),
            &canvas,
            &state_of(state.2, &state.1),
            &[],
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut state.0,
        );
    };
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(428., 168.))
        .build_ui_state(draw, (Vec::new(), "p/Testi/Testi cab.wav".into(), &lists));
    harness.run_steps(4);

    // Both pickers are found by their own words and never by the other's alone: the folder
    // picker names the folder, and the loaded file's name is the file's own, folder's share
    // of it included.
    assert!(harness.query_by_label("Cab Loader: pack").is_some());
    assert!(
        harness.query_by_label_contains("Cab Loader: pack: Testi").is_none(),
        "the closed picker reads Cab Loader: pack only"
    );
    harness.get_by_label("Cab Loader: pack").click();
    harness.run();
    assert!(
        harness.query_by_label_contains("Cab Loader: pack: Testi").is_some(),
        "the folder picker's list names the folder"
    );
    harness.run();

    harness.get_by_label("Cab Loader: cab file").click();
    harness.run();
    assert!(
        harness.query_by_label_contains("Cab Loader: cab file: Testi cab").is_some(),
        "the file list names the loaded file, whole name, folder's share included"
    );
    // Stepping with the arrows changes the file of the chosen folder.
    harness.get_by_label("Cab Loader: next file").click();
    harness.run();
    let paths: Vec<String> = harness
        .state()
        .0
        .iter()
        .filter(|action| action.id == "device.setNamFile")
        .filter_map(|a| a.params.get("path").and_then(|p| p.as_str().map(str::to_owned)))
        .collect();
    assert_eq!(paths, ["p/Testi/K III bright.wav"], "the next arrow steps to the neighbour file");

    // The folder artwork sits in the pack row's own margin, before its name.
    let icon_at = Rect::from_min_size(Pos2::new(8.0, 4.0), Vec2::splat(14.0));
    assert!(
        harness
            .output()
            .shapes
            .iter()
            .any(|shape| matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.calc_bounds().intersects(icon_at))),
        "the pack row carries the folder's artwork"
    );

    // The picker stays inside its row: the icon's own margin comes out of its width, so it
    // never reaches under the stepper beside it (the stepper starts at x = 384).
    let picker = harness.get_by_label("Cab Loader: pack").rect();
    assert!(picker.right() <= 384.0, "the pack picker ends inside its row, not under the stepper: {picker:?}");
}

#[test]
fn sample_stop_is_only_visible_while_recording() {
    use egui_kittest::kittest::Queryable;
    for recording in [false, true] {
        let mut harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .with_size(Vec2::new(600., 220.))
            .build_ui(move |ui| {
                crate::kit::theme::install(ui.ctx());
                ui.ctx().data_mut(|d| d.insert_temp(sample_source_id(TrackId(1), 0).with("recording"), recording));
                sample_recording(
                    ui,
                    Rect::from_min_size(Pos2::new(8., 8.), Vec2::new(550., 180.)),
                    TrackId(1),
                    &serde_json::json!(0),
                    sample_source_id(TrackId(1), 0),
                    &mut Vec::new(),
                );
            });
        harness.run_steps(4);
        assert!(harness.query_by_label("Input: No input").is_some());
        assert_eq!(harness.query_by_label("Stop").is_some(), recording);
    }
}

#[test]
fn historical_sampler_waveforms_keep_recording_controls() {
    use egui_kittest::kittest::Queryable;
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let mut canvas = DeviceUi::clone(panel.ui.as_ref().unwrap());
    canvas.controls.retain(|c| !matches!(c.widget, Some(Widget::SampleRecording)));
    canvas.controls.iter_mut().find(|c| matches!(c.widget, Some(Widget::SampleWaveform))).unwrap().bounds =
        [0., 22., 900., 76.];
    let canvas = Arc::new(canvas);
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(916., 184.)).build_ui(move |ui| {
            crate::kit::theme::install(ui.ctx());
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 220.)),
                &canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &[],
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
    harness.run_steps(4);
    assert!(harness.query_by_label("Input: No input").is_some());
    assert!(harness.query_by_label_contains("Record").is_some());
}

#[test]
fn envelope_geometry_is_cumulative_and_padded_at_all_extremes() {
    let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(284., 40.));
    for adsr in [false, true] {
        for level in [0., 0.5, 1.] {
            for time in [0., 0.001, 0.2, 10.] {
                let plot = EnvelopePlot::new(bounds, [time, 0., level, 0.], if adsr { 30. } else { 20. }, adsr);
                assert_eq!(plot.points[1].x, plot.points[2].x, "zero decay must reach A");
                if adsr {
                    assert_eq!(plot.points[3].x, plot.points[4].x, "zero release must reach S");
                }
                for p in &plot.points[..if adsr { 5 } else { 3 }] {
                    assert!(bounds.shrink(5.).contains(*p), "{p:?}");
                }
                assert!((plot.time(plot.x(time)) - time).abs() < 1e-4);
            }
        }
    }
}

#[test]
fn sampler_tabs_render_with_sdk_controls_and_dispatch() {
    use egui_kittest::kittest::Queryable;
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.clone().unwrap();
    let mut parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let empty_canvas = canvas.clone();
    let empty_parameters = parameters.clone();
    let mut empty =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(916., 184.)).build_ui(move |ui| {
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 220.)),
                &empty_canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &empty_parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
    empty.run_steps(2);
    assert!(empty.query_by_label("Warp").is_none());
    // The middle of the control bound to `param` whose gesture sets `value`, in `canvas`.
    let button = |canvas: &DeviceUi, param: &str, value: u16| {
        let c = canvas
            .controls
            .iter()
            .find(|c| {
                c.x.as_ref().is_some_and(|b| b.parameter == param)
                    && matches!(c.gesture, UiGesture::Set(v) | UiGesture::Tab(v) if v == value)
            })
            .unwrap();
        Pos2::new(c.bounds[0] + c.bounds[2] / 2., c.bounds[1] + c.bounds[3] / 2.)
    };
    let actions = click(&canvas, &parameters, button(&canvas, "mode", 1));
    assert!(actions.iter().any(|a| a.params["param"] == "mode" && a.params["value"] == 1.), "mode");
    // The pages are in the header strip: Controls and More are tabs a second click closes.
    let header = panel.header.clone().unwrap();
    for (current, tab, expected) in [(0., 1, 1.), (1., 1, 0.), (1., 3, 3.), (3., 3, 0.), (3., 0, 0.)] {
        parameters.iter_mut().find(|p| p.id == "panel_view").unwrap().value = current;
        let actions = click(&header, &parameters, button(&header, "panel_view", tab));
        assert!(
            actions.iter().any(|a| a.params["param"] == "panel_view" && a.params["value"] == expected),
            "{current} -> {expected}: {actions:?}"
        );
    }
    parameters.iter_mut().find(|p| p.id == "panel_view").unwrap().value = 1.;
    for (id, value) in [
        ("attack", 0.1),
        ("decay", 0.2),
        ("sustain", 0.6),
        ("release", 0.3),
        ("filter_attack", 0.1),
        ("filter_decay", 0.2),
        ("filter_sustain", 0.6),
        ("filter_release", 0.3),
        ("pitch_attack", 0.1),
        ("pitch_decay", 0.2),
        ("pitch_env", 12.),
    ] {
        parameters.iter_mut().find(|p| p.id == id).unwrap().value = value;
    }
    for (name, param, index) in [
        ("AMP_envelope", "attack", 1),
        ("AMP_envelope", "decay", 2),
        ("AMP_envelope", "release", 4),
        ("FILTER_envelope", "filter_attack", 1),
        ("FILTER_envelope", "filter_decay", 2),
        ("FILTER_envelope", "filter_release", 4),
        ("PITCH_envelope", "pitch_attack", 1),
        ("PITCH_envelope", "pitch_decay", 2),
    ] {
        let control = canvas.controls.iter().find(|c| c.id == name).unwrap();
        let [x, y, w, h] = control.bounds;
        let adsr = index == 4 || !param.starts_with("pitch");
        let plot = EnvelopePlot::new(
            Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)),
            [0.1, 0.2, if adsr { 0.6 } else { 0.625 }, 0.3],
            if adsr { 30. } else { 20. },
            adsr,
        );
        let offset = Vec2::new(3., 1.);
        let start = plot.points[index] + offset;
        assert!(click(&canvas, &parameters, start).is_empty(), "click must not jump {name}");
        // Each drag moves its stage to `target`; release goes to 2 s, as 0.5 s is closer than a
        // drag's least distance on the narrow graph.
        let target = if index == 4 { 2. } else { 0.5 };
        let time = target
            + if index == 2 {
                0.1
            } else if index == 4 {
                0.3
            } else {
                0.
            };
        let end = Pos2::new(plot.x(time) + if index == 4 { plot.hold } else { 0. }, plot.points[index].y) + offset;
        let actions = pointer_gesture(&canvas, &parameters, start, Some(end));
        assert!(
            actions
                .iter()
                .any(|a| a.params["param"] == param && (a.params["value"].as_f64().unwrap() - target).abs() < 1e-5),
            "{param}: {actions:?}"
        );
        assert!(actions.iter().all(|a| a.params["gesture"].is_string()), "a drag is one gesture: {actions:?}");
        let reset = pointer_gesture_with_clicks(&canvas, &parameters, start, None, 2);
        let default = parameters.iter().find(|p| p.id == param).unwrap().default;
        assert!(
            reset.iter().any(|a| a.params["param"] == param && a.params["value"] == default),
            "reset {param}: {reset:?}"
        );
    }
    for (name, index, param, expected) in [
        // Eight pixels down (past a drag's least distance) of a 36 px graph's 20 px field.
        ("AMP_envelope", 3, "sustain", 0.6 - 8. / 20.),
        ("FILTER_envelope", 3, "filter_sustain", 0.6 - 8. / 20.),
        ("PITCH_envelope", 1, "pitch_env", 12. - 96. * 8. / 20.),
    ] {
        let control = canvas.controls.iter().find(|c| c.id == name).unwrap();
        let [x, y, w, h] = control.bounds;
        let adsr = index == 3;
        let plot = EnvelopePlot::new(
            Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)),
            [0.1, 0.2, if adsr { 0.6 } else { 0.625 }, 0.3],
            if adsr { 30. } else { 20. },
            adsr,
        );
        let start = plot.points[index];
        let actions = pointer_gesture(&canvas, &parameters, start, Some(start + Vec2::new(0., 8.)));
        assert!(
            actions
                .iter()
                .any(|a| a.params["param"] == param && (a.params["value"].as_f64().unwrap() - expected).abs() < 1e-5),
            "vertical {param}: {actions:?}"
        );
    }
    for (id, value) in [("attack", 0.), ("decay", 0.), ("sustain", 0.78)] {
        parameters.iter_mut().find(|p| p.id == id).unwrap().value = value;
    }
    let zero = EnvelopePlot::new(
        {
            let c = canvas.controls.iter().find(|c| c.id == "AMP_envelope").unwrap();
            Rect::from_min_size(Pos2::new(c.bounds[0], c.bounds[1]), Vec2::new(c.bounds[2], c.bounds[3]))
        },
        [0., 0., 0.78, 0.3],
        30.,
        true,
    );
    let actions =
        pointer_gesture(&canvas, &parameters, zero.points[2], Some(Pos2::new(zero.x(0.05), zero.points[2].y)));
    assert!(
        actions
            .iter()
            .any(|a| a.params["param"] == "decay" && (a.params["value"].as_f64().unwrap() - 0.05).abs() < 1e-5)
    );
    assert!(!actions.iter().any(|a| a.params["param"] == "attack"));
    parameters.iter_mut().find(|p| p.id == "panel_view").unwrap().value = 1.;
    let preview = canvas.controls.iter().find(|c| c.id == "lfo_preview").unwrap().bounds;
    // The rate follows the pointer across the drawing: half way is 0.01 · 2000^0.5 Hz.
    let from = Pos2::new(preview[0] + 20., preview[1] + preview[3] / 2.);
    let actions = pointer_gesture(&canvas, &parameters, from, Some(Pos2::new(preview[0] + preview[2] / 2., from.y)));
    assert!(actions.iter().any(
        |a| a.params["param"] == "lfo_rate" && (a.params["value"].as_f64().unwrap() - 0.4472136).abs() < 0.001
    ));
    assert!(!actions.iter().any(|a| a.params["param"] == "lfo_pitch"));
    parameters.iter_mut().find(|p| p.id == "panel_view").unwrap().value = 0.;
    let middle = |param: &str| {
        let c = canvas
            .controls
            .iter()
            .find(|c| c.x.as_ref().or(c.y.as_ref()).is_some_and(|b| b.parameter == param))
            .unwrap();
        Pos2::new(c.bounds[0] + c.bounds[2] / 2., c.bounds[1] + c.bounds[3] / 2.)
    };
    let actions = click(&canvas, &parameters, middle("warp"));
    assert!(actions.iter().any(|a| a.params["param"] == "warp" && a.params["value"] == 1.));
    let gain = middle("gain");
    let actions = pointer_gesture(&canvas, &parameters, gain, Some(gain - Vec2::new(0., 10.)));
    assert!(
        actions
            .iter()
            .any(|a| a.params["param"] == "gain" && (a.params["value"].as_f64().unwrap() - 1.8).abs() < 0.001),
        "{actions:?}"
    );
    assert!(
        canvas
            .controls
            .iter()
            .any(|c| c.x.as_ref().is_some_and(|b| b.parameter == "filter_slope")
                && matches!(c.widget, Some(Widget::Menu)))
    );
    for (mode, playback, param) in [(0., 0., "start"), (0., 1., "start"), (0., 2., "loop_start"), (1., 2., "start")] {
        parameters.iter_mut().find(|p| p.id == "mode").unwrap().value = mode;
        parameters.iter_mut().find(|p| p.id == "playback").unwrap().value = playback;
        // The S marker at the waveform's left (62 + 6) and 6 px into its field (4 + 6); a quarter
        // of the field's 826 px further.
        let actions = pointer_gesture(&canvas, &parameters, Pos2::new(68., 10.), Some(Pos2::new(68. + 206.5, 10.)));
        assert!(
            actions
                .iter()
                .any(|a| a.params["param"] == param && (a.params["value"].as_f64().unwrap() - 0.25).abs() < 0.001),
            "{param}: {actions:?}"
        );
        assert!(!actions.iter().any(|a| a.params["param"] == if param == "start" { "loop_start" } else { "start" }));
    }
    for view in [0., 1., 2.] {
        parameters.iter_mut().find(|p| p.id == "panel_view").unwrap().value = view;
        parameters.iter_mut().find(|p| p.id == "mode").unwrap().value = 0.;
        parameters.iter_mut().find(|p| p.id == "playback").unwrap().value = 2.;
        for control in &canvas.controls {
            if control.widget.is_none() || matches!(control.widget, Some(Widget::Number { bordered: true, .. })) {
                continue;
            }
            let Some(binding) = control.x.as_ref().or(control.y.as_ref()) else {
                continue;
            };
            if control.visible_when.as_ref().is_some_and(|v| {
                v.evaluate(&|id, norm, log| {
                    parameters
                        .iter()
                        .find(|p| p.id == id)
                        .map_or(0., |p| if norm { normalized(p, log) } else { p.value })
                }) <= 0.
            }) {
                continue;
            }
            let mut edited = parameters.clone();
            let p = edited.iter_mut().find(|p| p.id == binding.parameter).unwrap();
            // Playback's last value (Slices) puts the slice controls in its place; One shot keeps it.
            p.value = if p.id == "playback" {
                1.
            } else if p.default == p.min {
                p.max
            } else {
                p.min
            };
            let expected = p.default;
            let [x, y, w, h] = control.bounds;
            let actions = pointer_gesture_with_clicks(&canvas, &edited, Pos2::new(x + w / 2., y + h / 2.), None, 2);
            assert!(
                actions
                    .iter()
                    .rev()
                    .find(|a| a.params["param"] == binding.parameter)
                    .is_some_and(|a| a.params["value"] == expected),
                "double-click {}: {actions:?}",
                control.id
            );
        }
    }
    for playback in [0., 1., 2.] {
        parameters.iter_mut().find(|p| p.id == "panel_view").unwrap().value = 3.;
        parameters.iter_mut().find(|p| p.id == "playback").unwrap().value = playback;
        for id in ["loop_start", "loop_end"] {
            let visible = canvas.controls.iter().filter(|c| c.y.as_ref().is_some_and(|b| b.parameter == id)).any(|c| {
                c.visible_when
                    .as_ref()
                    .unwrap()
                    .evaluate(&|id, _, _| parameters.iter().find(|p| p.id == id).unwrap().value)
                    > 0.
            });
            assert!(visible);
        }
    }
    parameters.iter_mut().find(|p| p.id == "panel_view").unwrap().value = 0.;
    for (id, expected) in [("cutoff", 3100. * 1000_f64.powf(0.05)), ("resonance", 0.707 + 9.9 * 0.05)] {
        let at = middle(id);
        let actions = pointer_gesture(&canvas, &parameters, at, Some(at - Vec2::new(0., 10.)));
        assert!(
            actions
                .iter()
                .any(|a| a.params["param"] == id && (a.params["value"].as_f64().unwrap() - expected).abs() < 1e-6),
            "{id}: {actions:?}"
        );
    }
    for (view, mode, filename) in [
        (0., 0., "sampler-simple.png"),
        (0., 0., "sampler-loop.png"),
        (1., 0., "sampler-envelopes.png"),
        (1., 0., "sampler-envelopes-zero-light.png"),
        (0., 1., "sampler-grain.png"),
        (2., 1., "sampler-lfo.png"),
    ] {
        parameters.iter_mut().find(|p| p.id == "source_bpm").unwrap().value = 120.;
        parameters.iter_mut().find(|p| p.id == "panel_view").unwrap().value = view;
        parameters.iter_mut().find(|p| p.id == "mode").unwrap().value = mode;
        parameters.iter_mut().find(|p| p.id == "lfo_pitch").unwrap().value = 3.;
        parameters.iter_mut().find(|p| p.id == "playback").unwrap().value =
            if filename == "sampler-simple.png" { 0. } else { 2. };
        for (id, normal) in [
            ("attack", 0.1),
            ("decay", 0.2),
            ("filter_attack", 0.1),
            ("filter_decay", 0.2),
            ("pitch_attack", 0.1),
            ("pitch_decay", 0.2),
        ] {
            parameters.iter_mut().find(|p| p.id == id).unwrap().value =
                if filename.contains("zero") { 0. } else { normal };
        }
        let light =
            crate::kit::theme::built_in_themes().into_iter().find(|(id, _)| *id == "suhina-light").unwrap().1.colors;
        let preview_canvas = canvas.clone();
        let preview_parameters = parameters.clone();
        let mut harness = egui_kittest::Harness::builder()
            .allow_missing_glyphs()
            .with_size(Vec2::new(916., 184.))
            .build_ui(move |ui| {
                crate::kit::theme::install(ui.ctx());
                if filename.contains("light") {
                    crate::kit::theme::use_colors(ui.ctx(), &light);
                }
                let data = Arc::new(suhina_engine::AudioData {
                    sample_rate: 48000,
                    channels: 1,
                    samples: (0..4800).map(|i| (i as f32 * 0.17).sin() * (1. - i as f32 / 4800.)).collect(),
                });
                ui.ctx().data_mut(|d| d.insert_temp(sample_source_id(TrackId(1), 0), data));
                ui.ctx().data_mut(|d| {
                    let mut positions = [None::<f32>; 32];
                    positions[0] = Some(0.22);
                    positions[1] = Some(0.67);
                    d.insert_temp(sample_source_id(TrackId(1), 0).with("position"), positions);
                    d.insert_temp(sample_source_id(TrackId(1), 0).with("name"), "Sampler-test.wav".to_string());
                });
                show(
                    ui,
                    Rect::from_min_size(Pos2::new(8., 8.), Vec2::new(900., 168.)),
                    &preview_canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &preview_parameters,
                    TrackId(1),
                    &crate::detail::detail_view::DeviceAt(vec![0]),
                    &mut Vec::new(),
                );
            });
        harness.run_steps(4);
        snapshot(&mut harness, filename);
        if filename == "sampler-simple.png" {
            assert!(harness.query_by_label("Warp").is_some());
            harness.get_by_label("warp mode").click();
            harness.run_steps(4);
            for mode in ["Repitch", "Rhythmic", "Tonal", "Texture", "Smooth", "HighQuality"] {
                assert!(harness.query_by_label(mode).is_some(), "{mode}");
            }
            snapshot(&mut harness, "sampler-warp-menu.png");
        }
        crate::kit::theme::use_colors(&harness.ctx, &crate::kit::theme::Colors::new());
        if view == 2. {
            harness.get_by_label("lfo shape").click();
            harness.run_steps(4);
            assert!(harness.query_by_label("Random").is_some());
            snapshot(&mut harness, "sampler-lfo-menu.png");
            harness.get_by_label("Random").click();
            harness.run_steps(4);
            assert!(harness.query_by_label("Random").is_none());
        }
    }
}
fn parameter(id: &str, logarithmic: bool) -> GraphParameter {
    GraphParameter {
        text: String::new(),
        default: 0.5,
        ui: Default::default(),
        control: Default::default(),
        unit: String::new(),
        id: id.into(),
        name: id.into(),
        min: if logarithmic { 20.0 } else { 0.0 },
        max: if logarithmic { 20000.0 } else { 1.0 },
        value: if logarithmic { 1000.0 } else { 0.5 },
        modulation: None,
        modulatable: true,
        travel: Default::default(),
    }
}

#[test]
fn delay_panel_renders_and_selector_dispatches_a_literal() {
    let graph = super::delay_example::build().unwrap();
    let parameters: Vec<_> = graph.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let canvas = Arc::new(graph.ui.unwrap());
    let preview_canvas = canvas.clone();
    let preview_parameters = parameters.clone();
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(956., 180.)).build_ui(move |ui| {
            crate::kit::theme::install(ui.ctx());
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(944., 168.)),
                &preview_canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &preview_parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
    harness.run();
    for control in &canvas.controls {
        for drawing in control.drawings().iter() {
            if let Draw::Text { text, size, parameter: None, position, align, .. } = drawing {
                let galley = harness.ctx.fonts_mut(|fonts| {
                    fonts.layout_no_wrap(text.clone(), egui::FontId::proportional(*size), Color32::WHITE)
                });
                let x = position[0].evaluate(&|_, _, _| 0.);
                if x < 0. || x > control.bounds[2] {
                    continue;
                }
                let width =
                    if *align == TextAlign::Center { 2. * x.min(control.bounds[2] - x) } else { control.bounds[2] - x };
                assert!(
                    galley.size().x <= width + 0.5,
                    "{} caption clipped: {} > {}",
                    control.id,
                    galley.size().x,
                    width
                );
            }
        }
    }
    snapshot(&mut harness, "delay-panel.png");
    let nord =
        crate::kit::theme::built_in_themes().into_iter().find(|(id, _)| *id == "nord").map(|(_, theme)| theme).unwrap();
    crate::kit::theme::use_colors(&harness.ctx, &nord.colors);
    harness.run();
    snapshot(&mut harness, "delay-panel-nord.png");
    crate::kit::theme::use_colors(&harness.ctx, &crate::kit::theme::Colors::new());
    use egui_kittest::kittest::Queryable;
    let mut narrow_parameters = parameters.clone();
    for p in &mut narrow_parameters {
        p.value = match p.id.as_str() {
            "cutoff" => 4010.0,
            "width" => 2.4,
            "offset_left" => -33.3,
            "offset_right" => 33.3,
            _ => p.value,
        };
    }
    let narrow_canvas = canvas.clone();
    let mut narrow =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(956., 180.)).build_ui(move |ui| {
            crate::kit::theme::install(ui.ctx());
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(944., 168.)),
                &narrow_canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &narrow_parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
    narrow.run();
    narrow.get_by_label("Feedback").click();
    narrow.run();
    snapshot(&mut narrow, "delay-focus.png");
    let mut time_parameters = parameters.clone();
    for p in &mut time_parameters {
        if p.id.starts_with("sync_") {
            p.value = 0.0;
        }
        if p.id.starts_with("time_") {
            p.value = 427.0;
        }
    }
    let time_canvas = canvas.clone();
    let mut time_harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(956., 180.)).build_ui(move |ui| {
            crate::kit::theme::install(ui.ctx());
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(944., 168.)),
                &time_canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &time_parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
    time_harness.run();
    snapshot(&mut time_harness, "delay-time-panel.png");
    let start = Pos2::new(64., 110.);
    let clicked = click(&canvas, &parameters, start);
    assert!(
        clicked.iter().all(|a| a.params["param"] == "offset_left" && a.params["value"] == 0.0),
        "clicking a drag field must preserve its value"
    );
    let offset = pointer_gesture(&canvas, &parameters, start, Some(start - Vec2::new(0., 12.)));
    assert!(
        offset
            .iter()
            .any(|a| a.params["param"] == "offset_left" && (a.params["value"].as_f64().unwrap() - 1.998).abs() < 1e-6)
    );
    assert!(offset.iter().any(|a| a.params["param"] == "offset_left" && a.params["gesture"].is_string()));
    let actions = click(&canvas, &parameters, Pos2::new(100., 151.));
    assert!(actions.iter().any(|a| a.params["param"] == "mode" && a.params["value"] == 1.0));
    let mut time_parameters = parameters.clone();
    for p in &mut time_parameters {
        if p.id.starts_with("sync_") {
            p.value = 0.0;
        }
    }
    assert!(
        click(&canvas, &time_parameters, Pos2::new(89., 59.))
            .iter()
            .all(|a| !a.params["param"].as_str().unwrap_or_default().starts_with("division_")),
        "hidden tempo field must not intercept clicks"
    );
    let actions = click(&canvas, &time_parameters, Pos2::new(35., 59.));
    assert!(actions.iter().any(|a| a.params["param"] == "sync_left" && a.params["value"] == 1.0));
}
/// A canvas dropdown has the standard popup frame, as every other dropdown, and its rows are the
/// kit's menu rows, which `list-row[kind="menu"]` styles (#1239, #1688).
#[test]
fn a_canvas_dropdown_has_the_standard_popup_frame_and_menu_row_rules_reach_its_rows() {
    use egui_kittest::kittest::Queryable;
    let graph = super::delay_example::build().unwrap();
    let parameters: Vec<_> = graph.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let canvas = Arc::new(graph.ui.unwrap());
    let skin = crate::kit::skin::Skin {
        css: Some(Arc::from("list-row[kind=\"menu\"] { color: #00ff00; }")),
        ..Default::default()
    };
    crate::kit::skin::configure(&skin);
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(956., 300.)).build_ui(move |ui| {
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(944., 168.)),
                &canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
    harness.run();
    harness.get_by_label("Motion waveform").click();
    harness.run();
    harness.run();
    let row = harness.get_by_label("Wander").rect();
    let visuals = harness.ctx.global_style().visuals.clone();
    let frames: Vec<_> = harness
        .output()
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.rect.contains_rect(row) && rect.rect != shape.clip_rect => {
                Some(rect.clone())
            }
            _ => None,
        })
        .collect();
    crate::kit::skin::configure(&crate::kit::skin::Skin::default());
    assert!(
        frames.iter().any(|frame| frame.fill == visuals.window_fill
            && frame.stroke == visuals.window_stroke
            && frame.corner_radius == visuals.menu_corner_radius),
        "the menu's frame is egui's popup frame: {frames:?}"
    );
    // A row's text without a color of its own takes the text shape's.
    let ink = harness.output().shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.job.text == "Wander" => {
            let own = text.galley.job.sections[0].format.color;
            Some(if own == Color32::PLACEHOLDER { text.fallback_color } else { own })
        }
        _ => None,
    });
    assert_eq!(ink, Some(Color32::from_rgb(0, 0xFF, 0)), "the menu row's color reaches a row");
}
#[test]
fn delay_menus_open_choose_and_cancel_without_spurious_edits() {
    use egui_kittest::kittest::Queryable;
    let graph = super::delay_example::build().unwrap();
    let parameters: Vec<_> = graph.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let canvas = Arc::new(graph.ui.unwrap());
    let reset_canvas = canvas.clone();
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(956., 210.)).build_ui_state(
            move |ui, state: &mut (Vec<GraphParameter>, Vec<Action>)| {
                crate::kit::theme::install(ui.ctx());
                let mut actions = Vec::new();
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(944., 168.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &state.0,
                    TrackId(1),
                    &crate::detail::detail_view::DeviceAt(vec![0]),
                    &mut actions,
                );
                for a in &actions {
                    if let Some(p) = state.0.iter_mut().find(|p| a.params["param"] == p.id) {
                        p.value = a.params["value"].as_f64().unwrap();
                    }
                }
                state.1.extend(actions);
            },
            (parameters, Vec::new()),
        );
    harness.run();
    harness.get_by_label("Motion waveform").click();
    harness.run();
    assert!(harness.state().1.is_empty(), "opening Wave must not edit the parameter");
    snapshot(&mut harness, "delay-wave-menu.png");
    harness.get_by_label("Wander").click();
    harness.run();
    assert_eq!(harness.state().1.len(), 1);
    assert_eq!(harness.state().1[0].params["param"], "mod_shape");
    assert_eq!(harness.state().1[0].params["value"], 6.0);
    assert!(harness.state().1[0].params["gesture"].is_string());
    harness.get_by_label("Motion rate mode").click();
    harness.run();
    assert_eq!(harness.state().1.len(), 1);
    snapshot(&mut harness, "delay-rate-menu.png");
    harness.get_by_label("Triplet").click();
    harness.run();
    assert_eq!(harness.state().1.len(), 2);
    assert_eq!(harness.state().1[1].params["param"], "mod_rate_mode");
    assert_eq!(harness.state().1[1].params["value"], 3.0);
    harness.get_by_label("Motion rate mode").click();
    harness.run();
    harness.key_combination(&[egui::Key::Escape]);
    harness.run();
    assert_eq!(harness.state().1.len(), 2, "Escape must not edit a parameter");
    assert!(harness.query_by_label("Motion details").is_none());
    assert!(harness.query_by_label("Motion waveform").is_some());
    assert!(harness.query_by_label("Morph").is_some());
    assert!(harness.query_by_label("Delay depth").is_some());
    assert!(harness.query_by_label("Filter depth").is_some());
    harness.get_by_label("Motion rhythm").click();
    harness.run();
    assert_eq!(harness.state().1.len(), 2);
    snapshot(&mut harness, "delay-rhythm-menu.png");
    let before = harness.get_by_label("1/8 T").rect();
    harness.hover_at(egui::pos2(before.right() + 8., before.center().y));
    harness.run();
    assert_eq!(before, harness.get_by_label("1/8 T").rect(), "hovering the scroll bar must not resize menu content");
    snapshot(&mut harness, "delay-rhythm-hover.png");
    harness.get_by_label("1/8 T").click();
    harness.run();
    assert_eq!(harness.state().1.last().unwrap().params["param"], "mod_division");
    assert_eq!(harness.state().1.last().unwrap().params["value"], 8.);
    harness.get_by_label("Motion rate mode").click();
    harness.run();
    harness.get_by_label("16th steps").click();
    harness.run();
    harness.get_by_label("Motion rhythm").click();
    harness.run();
    harness.get_by_label("3 x 1/16").click();
    harness.run();
    assert_eq!(harness.state().1.last().unwrap().params["value"], 3.);
    harness.get_by_label("Motion rate mode").click();
    harness.run();
    harness.get_by_label("Time").click();
    harness.run();
    assert!(harness.query_by_label("Motion rhythm").is_none());
    assert!(harness.query_by_label("mod time").is_some());
    assert!(harness.query_by_label("motion_time").is_none());
    harness.get_by_label("Left delay").click();
    harness.run();
    harness.get_by_label("1/4").click();
    harness.run();
    assert_eq!(harness.state().1.last().unwrap().params["param"], "division_left");
    assert_eq!(harness.state().1.last().unwrap().params["value"], 4.);
    harness.get_by_label("Left timing mode").click();
    harness.run();
    assert!(harness.query_by_label("Left delay").is_none());
    assert!(harness.query_by_label("time left").is_some());
    snapshot(&mut harness, "delay-motion.png");

    let feedback = |parameters: &[GraphParameter]| parameters.iter().find(|p| p.id == "feedback").unwrap().value;
    harness.get_by_label("Feedback").click();
    harness.run();
    let before = feedback(&harness.state().0);
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    let normal = feedback(&harness.state().0);
    assert!(normal > before, "the constructed dial accepts keyboard edits");
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowUp);
    harness.run();
    let fine = feedback(&harness.state().0);
    assert!(fine > normal && fine - normal < normal - before, "Shift makes the keyboard step finer");
    let at = harness.get_by_label("Feedback").rect().center();
    let reset = pointer_gesture_with_clicks(&reset_canvas, &harness.state().0, at, None, 2);
    assert!(reset.iter().any(|a| a.params["param"] == "feedback" && a.params["value"] == before));
    for action in reset {
        if let Some(p) = harness.state_mut().0.iter_mut().find(|p| action.params["param"] == p.id) {
            p.value = action.params["value"].as_f64().unwrap();
        }
        harness.state_mut().1.push(action);
    }
    assert_eq!(feedback(&harness.state().0), before, "double click restores the default");
    assert!(harness.state().1.iter().any(|a| a.params["param"] == "feedback" && a.params["gesture"].is_string()));
}
/// Saves a picture of `harness` to `target/` for the design review when
/// `SUHINA_UI_SNAPSHOTS` is set; drawing it needs a GPU adapter, which test machines may lack.
#[test]
fn sampler_slice_controls_replace_loop_fields() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.clone().unwrap();
    let parameters: Vec<_> = panel
        .parameters
        .iter()
        .map(|p| GraphParameter::new(p, if p.id == "playback" { 3. } else { p.default }))
        .collect();
    for (id, expected) in [("loop_start", false), ("loop_end", false), ("sensitivity", true), ("slice_by", true)] {
        let visible =
            canvas.controls.iter().filter(|c| c.x.iter().chain(c.y.iter()).any(|b| b.parameter == id)).any(|c| {
                c.visible_when
                    .as_ref()
                    .is_none_or(|v| v.evaluate(&|id, _, _| parameters.iter().find(|p| p.id == id).unwrap().value) > 0.)
            });
        assert_eq!(visible, expected, "{id}");
    }
    let sensitivity =
        canvas.controls.iter().find(|c| c.y.as_ref().is_some_and(|b| b.parameter == "sensitivity")).unwrap();
    let [x, y, w, h] = sensitivity.bounds;
    let center = Pos2::new(x + w / 2., y + h / 2.);
    let actions = pointer_gesture(&canvas, &parameters, center, Some(center - Vec2::new(0., 20.)));
    assert!(actions.iter().any(|a| a.params["param"] == "sensitivity"));
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(916., 184.)).build_ui(move |ui| {
            crate::kit::theme::install(ui.ctx());
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 220.)),
                &canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
    harness.run_steps(2);
    snapshot(&mut harness, "sampler-slices.png");
}
#[test]
fn waveform_manual_edit_navigation_and_inactive_colors() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.clone().unwrap();
    let parameters: Vec<_> = panel
        .parameters
        .iter()
        .map(|p| {
            let value = match p.id.as_str() {
                "playback" | "slice_by" => 3.,
                "start" => 0.2,
                "end" => 0.8,
                _ => p.default,
            };
            GraphParameter::new(p, value)
        })
        .collect();
    let ctx = egui::Context::default();
    let id = sample_source_id(TrackId(1), 0);
    let source = Arc::new(suhina_engine::AudioData {
        sample_rate: 48000,
        channels: 1,
        samples: (0..48000).map(|i| (i as f32 * 0.05).sin()).collect(),
    });
    ctx.data_mut(|d| {
        d.insert_temp(id, source.clone());
        d.insert_temp(id.with("manual-points"), Arc::<[f64]>::from([0.3, 0.5]));
    });
    let mut edits = Vec::new();
    let mut time = 0.;
    let mut frame = |position: Pos2, pressed: Option<bool>| {
        let edits_before = edits.len();
        time += 0.05;
        let mut events = vec![egui::Event::PointerMoved(position)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(916., 184.))),
                events,
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 220.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &crate::detail::detail_view::DeviceAt(vec![0]),
                    &mut actions,
                );
            },
        );
        output.textures_delta.clear();
        for action in actions {
            if action.id == "device.setSampleSlices" {
                let mut points: Vec<_> =
                    action.params["points"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
                points.sort_unstable_by(f64::total_cmp);
                points.dedup();
                ctx.data_mut(|d| d.insert_temp(id.with("manual-points"), Arc::<[f64]>::from(points)));
                edits.push(action);
            } else if !action.id.starts_with("preview.") {
                // A click on a slice plays it (preview); anything else is not expected.
                panic!("unexpected edit {action:?}");
            }
        }
        if pressed != Some(false) {
            assert_eq!(edits.len(), edits_before, "drag preview must not dispatch project edits");
        }
        output
    };
    // The waveform at (62, 0) of a canvas drawn at (0, 0), its field 6 px in at the sides and 4 at
    // the top and bottom.
    let field = Rect::from_min_max(Pos2::new(68., 4.), Pos2::new(894., 92.));
    let line = Pos2::new(SampleView::default().x(0.3, field), 80.);
    frame(line, None);
    let output = frame(line, None);
    assert_eq!(output.platform_output.cursor_icon, egui::CursorIcon::ResizeHorizontal);
    assert!(
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::LineSegment {stroke,..} if stroke.color==crate::kit::theme::studio("text-primary").gamma_multiply(0.18)))
    );
    frame(line, Some(true));
    let moved = Pos2::new(SampleView::default().x(0.6, field), 80.);
    let preview = frame(moved, None);
    assert_eq!(ctx.data(|d| d.get_temp::<Arc<[f64]>>(id.with("manual-points"))).unwrap().as_ref(), &[0.3, 0.5]);
    assert!(
        preview.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::LineSegment { points, stroke }
                if stroke.color == slice_line(marker_color()) && (points[0].x - moved.x).abs() < 0.01
        )),
        "the marker follows the pointer before the command is committed"
    );
    frame(moved, Some(false));
    let points = ctx.data(|d| d.get_temp::<Arc<[f64]>>(id.with("manual-points"))).unwrap();
    assert_eq!(points.len(), 2);
    assert!((points[1] - 0.6).abs() < 1e-6, "{points:?}");
    assert_eq!(points[0], 0.5);
    frame(moved, None);
    for _ in 0..2 {
        frame(moved, Some(true));
        frame(moved, Some(false));
    }
    assert_eq!(ctx.data(|d| d.get_temp::<Arc<[f64]>>(id.with("manual-points"))).unwrap().as_ref(), &[0.5]);
    let empty = Pos2::new(SampleView::default().x(0.4, field), 80.);
    frame(empty, None);
    frame(empty, Some(true));
    frame(empty, Some(false));
    frame(empty, Some(true));
    frame(empty, Some(false));
    let points = ctx.data(|d| d.get_temp::<Arc<[f64]>>(id.with("manual-points"))).unwrap();
    assert_eq!(points.len(), 2);
    assert!((points[0] - 0.4).abs() < 1e-6);
    let blank = Pos2::new(SampleView::default().x(0.7, field), 34.);
    frame(blank, None);
    frame(blank, Some(true));
    // Dragging the waveform away from a line: down zooms in, sideways moves.
    frame(blank + Vec2::new(-25., 20.), None);
    frame(blank + Vec2::new(-25., 20.), Some(false));
    let view =
        ctx.data(|d| d.get_temp::<(Option<Arc<suhina_engine::AudioData>>, SampleView)>(id.with("view"))).unwrap().1;
    assert!(view.span < 1.);
    assert!(view.start > 0.);
    for point in [0., 0.2, 0.4, 1.] {
        assert!((view.point(view.x(point, field), field) - point).abs() < 1e-6);
    }
    ctx.data_mut(|d| {
        d.insert_temp(id.with("view"), (Some(source.clone()), SampleView { start: 0.3, span: 4. / 48000. }))
    });
    frame(blank, None);
    let peaks = ctx.data(|d| d.get_temp::<SamplePeaks>(id.with("visible-peaks"))).unwrap();
    assert!(
        peaks.peaks.iter().filter(|p| **p > 0.1).count() > 500,
        "zoomed samples fill the viewport instead of leaving empty bins"
    );
    assert_eq!(edits.len(), 3, "navigation must not emit project edits; line drag commits once on release");
    // Committed once on release, each its own step: no gesture.
    assert!(edits.iter().all(|a| a.params.get("gesture").is_none()));
    let zoomed = view.dragged(blank, Vec2::new(1e6, -1e6), field, 48000);
    assert_eq!(zoomed, SampleView::default());
    let zoomed = view.dragged(blank, Vec2::new(-1e6, 1e6), field, 48000);
    assert!(zoomed.span >= 1. / 48000.);
    assert!(zoomed.start + zoomed.span <= 1.);
    ctx.data_mut(|d| {
        d.insert_temp(id, Arc::new(suhina_engine::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.; 32] }))
    });
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 220.)),
            &canvas,
            &crate::detail::device_widgets::PanelState::none(),
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut Vec::new(),
        )
    });
    output.textures_delta.clear();
    assert_eq!(
        ctx.data(|d| d.get_temp::<(Option<Arc<suhina_engine::AudioData>>, SampleView)>(id.with("view"))).unwrap().1,
        SampleView::default()
    );
    let snapshot_source = source.clone();
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(916., 184.)).build_ui(move |ui| {
            crate::kit::theme::install(ui.ctx());
            ui.ctx().data_mut(|d| {
                d.insert_temp(id, snapshot_source.clone());
                d.insert_temp(
                    id.with("manual-points"),
                    Arc::<[f64]>::from((1..30).map(|i| i as f64 / 30.).collect::<Vec<_>>()),
                );
            });
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(900., 220.)),
                &canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
    harness.run_steps(2);
    snapshot(&mut harness, "sampler-manual-navigation.png");
}

#[test]
fn automatic_boundary_drag_dispatches_one_correction_on_release() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.clone().unwrap();
    let parameters: Vec<_> = panel
        .parameters
        .iter()
        .map(|parameter| {
            let value = match parameter.id.as_str() {
                "mode" | "slice_by" => 2.,
                "slice_regions" => 4.,
                _ => parameter.default,
            };
            GraphParameter::new(parameter, value)
        })
        .collect();
    // The waveform at (62, 0) of a canvas drawn at (0, 0), its field 6 px in at the sides and 4 at
    // the top and bottom.
    let field = Rect::from_min_max(Pos2::new(68., 4.), Pos2::new(894., 92.));
    let from = Pos2::new(SampleView::default().x(0.25, field), 80.);
    let to = Pos2::new(SampleView::default().x(0.3, field), 80.);
    let actions = pointer_gesture(&canvas, &parameters, from, Some(to));
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0].id, "device.editSampleSlice");
    assert_eq!(actions[0].params["operation"], "move");
    assert_eq!(actions[0].params["identity"], 1);
    assert!((actions[0].params["point"].as_f64().unwrap() - 0.3).abs() < 1e-6);
}

#[test]
fn slice_and_marker_edits_name_a_device_inside_a_group_by_its_path() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.clone().unwrap();
    let with = |values: &[(&str, f64)]| -> Vec<_> {
        panel
            .parameters
            .iter()
            .map(|parameter| {
                let value = values.iter().find(|(id, _)| *id == parameter.id).map_or(parameter.default, |(_, v)| *v);
                GraphParameter::new(parameter, value)
            })
            .collect()
    };
    let at = crate::detail::detail_view::DeviceAt(vec![2, 0]);
    let field = Rect::from_min_max(Pos2::new(68., 4.), Pos2::new(894., 92.));
    let from = Pos2::new(SampleView::default().x(0.25, field), 80.);
    let to = Pos2::new(SampleView::default().x(0.3, field), 80.);
    // A manual boundary moved.
    let manual = with(&[("mode", 0.), ("playback", 3.), ("slice_by", 3.), ("slice_1", 0.25)]);
    let actions = pointer_gesture_at(&canvas, &manual, &at, from, Some(to), 1);
    assert!(actions.iter().any(|a| a.id == "device.setSampleSlices" && a.params["device"] == "2/0"), "{actions:?}");
    // The S marker dragged, then double-clicked back to its default.
    let plain = with(&[]);
    let marker = Pos2::new(68., 10.);
    let actions = pointer_gesture_at(&canvas, &plain, &at, marker, Some(Pos2::new(68. + 206.5, 10.)), 1);
    assert!(!actions.is_empty());
    assert!(actions.iter().all(|a| a.params["device"] == "2/0"), "{actions:?}");
    let actions = pointer_gesture_at(&canvas, &plain, &at, marker, None, 2);
    assert!(actions.iter().any(|a| a.params["param"] == "start" && a.params["device"] == "2/0"), "{actions:?}");
}

#[test]
fn boundary_dragged_past_the_end_stays_inside_the_trim() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.clone().unwrap();
    let parameters: Vec<_> = panel
        .parameters
        .iter()
        .map(|parameter| {
            let value = match parameter.id.as_str() {
                "mode" | "slice_by" => 2.,
                "slice_regions" => 4.,
                "end" => 0.6,
                _ => parameter.default,
            };
            GraphParameter::new(parameter, value)
        })
        .collect();
    let field = Rect::from_min_max(Pos2::new(68., 4.), Pos2::new(894., 92.));
    let from = Pos2::new(SampleView::default().x(0.25, field), 80.);
    let to = Pos2::new(SampleView::default().x(0.9, field), 80.);
    let actions = pointer_gesture(&canvas, &parameters, from, Some(to));
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0].params["operation"], "move");
    assert!((actions[0].params["point"].as_f64().unwrap() - 0.6).abs() < 1e-4, "{:?}", actions[0].params);
    assert!(actions[0].params["point"].as_f64().unwrap() < 0.6);
}

#[test]
fn stereo_peaks_preserve_separate_channel_levels() {
    let source = suhina_engine::AudioData { sample_rate: 48000, channels: 2, samples: [0.1, 0.8].repeat(16) };
    assert!(sample_channel_peaks(&source, (0, 16), Some(0)).iter().all(|peak| *peak == 0.1));
    assert!(sample_channel_peaks(&source, (0, 16), Some(1)).iter().all(|peak| *peak == 0.8));
}

#[test]
fn exactly_one_sampler_mode_is_selected_for_each_mode() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.as_ref().unwrap();
    for mode in [0., 1., 2.] {
        let parameters: Vec<_> = panel
            .parameters
            .iter()
            .map(|p| GraphParameter::new(p, if p.id == "mode" { mode } else { p.default }))
            .collect();
        let selected: Vec<_> = canvas
            .controls
            .iter()
            .filter(|c| {
                c.x.as_ref().is_some_and(|b| b.parameter == "mode") && control_selected(c, &Values::new(&parameters))
            })
            .collect();
        assert_eq!(selected.len(), 1);
        assert!(matches!(selected[0].gesture, UiGesture::Set(target) if f64::from(target) == mode));
    }
}

#[test]
fn sampler_fits_fixed_height_without_shrinking_parameter_rows() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.as_ref().unwrap();
    for available in [168., 180., 200., 220.] {
        let size = fitted_size(canvas, available);
        assert_eq!(size.y, 168., "the compact sampler never grows the fixed device row");
        let reduction = canvas.size[1] - size.y;
        for control in &canvas.controls {
            let [_, y, _, height] = fitted_control_bounds(control, reduction);
            assert!(y >= 0. && y + height <= available, "{} outside {available}px: {y}+{height}", control.id);
            if control.bounds[1] >= 138. {
                assert_eq!(height, control.bounds[3], "parameter row must retain readable size");
            }
        }
    }
    assert_eq!(fitted_size(canvas, 120.).y, 168., "smaller hosts scroll instead of crushing controls");
}

#[test]
fn unknown_tempo_has_a_time_grid_under_its_times_whatever_the_grid() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    for grid in [0., 3.] {
        let parameters: Vec<_> = panel
            .parameters
            .iter()
            .map(|p| GraphParameter::new(p, if p.id == "grid_division" { grid } else { p.default }))
            .collect();
        let context = egui::Context::default();
        let mut output = context.run_ui(Default::default(), |ui| {
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            ui.ctx().data_mut(|data| {
                data.insert_temp(
                    sample_source_id(TrackId(1), 0),
                    Arc::new(suhina_engine::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.; 20544] }),
                )
            });
            sample_waveform(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(832., 110.)),
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                0,
                &[],
                serde_json::json!(0),
                &mut Vec::new(),
                false,
                None,
                None,
            );
        });
        let lines = output.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::LineSegment { points, stroke } if points[0].x == points[1].x && *stroke == Stroke::new(1., crate::kit::theme::studio("text-primary").gamma_multiply(0.09)))).count();
        output.textures_delta.clear();
        // The times sit on their lines, so the lines stay with Grid off too.
        assert!(lines > 2, "grid setting {grid}: {lines} lines");
    }
}
fn snapshot<State>(harness: &mut egui_kittest::Harness<'_, State>, name: &str) {
    if std::env::var_os("SUHINA_UI_SNAPSHOTS").is_some() {
        harness.render().unwrap().save(format!("../../target/{name}")).unwrap();
    }
}
fn click(canvas: &Arc<DeviceUi>, parameters: &[GraphParameter], position: Pos2) -> Vec<Action> {
    pointer_gesture(canvas, parameters, position, None)
}
fn pointer_gesture(
    canvas: &Arc<DeviceUi>,
    parameters: &[GraphParameter],
    position: Pos2,
    drag_to: Option<Pos2>,
) -> Vec<Action> {
    pointer_gesture_with_clicks(canvas, parameters, position, drag_to, 1)
}
fn pointer_gesture_with_clicks(
    canvas: &Arc<DeviceUi>,
    parameters: &[GraphParameter],
    position: Pos2,
    drag_to: Option<Pos2>,
    clicks: usize,
) -> Vec<Action> {
    let at = crate::detail::detail_view::DeviceAt(vec![0]);
    pointer_gesture_at(canvas, parameters, &at, position, drag_to, clicks)
}
fn pointer_gesture_at(
    canvas: &Arc<DeviceUi>,
    parameters: &[GraphParameter],
    at: &crate::detail::detail_view::DeviceAt,
    position: Pos2,
    drag_to: Option<Pos2>,
    clicks: usize,
) -> Vec<Action> {
    let ctx = egui::Context::default();
    ctx.data_mut(|d| {
        d.insert_temp(
            sample_source_id(TrackId(1), 0),
            Arc::new(suhina_engine::AudioData { sample_rate: 48000, channels: 1, samples: vec![0.; 1024] }),
        )
    });
    let mut actions = Vec::new();
    let mut frames = vec![(position, None), (position, Some(true))];
    if let Some(end) = drag_to {
        frames.push((end, None));
    }
    frames.push((drag_to.unwrap_or(position), Some(false)));
    for _ in 1..clicks {
        frames.push((position, Some(true)));
        frames.push((position, Some(false)));
    }
    for (position, pressed) in frames {
        let events = pressed.map_or_else(
            || vec![egui::Event::PointerMoved(position)],
            |pressed| {
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]
            },
        );
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(canvas.size[0] + 12., canvas.size[1] + 12.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(canvas.size[0], canvas.size[1])),
                    canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    parameters,
                    TrackId(1),
                    at,
                    &mut actions,
                )
            },
        );
        output.textures_delta.clear();
    }
    actions
}

fn device_graph(device: &str) -> crate::detail::detail_view::GraphBox {
    use crate::detail::detail_view::{Detail, build};
    use suhina_engine::model::{Device, DeviceKind};
    let mut project = crate::demo::demo_project();
    project.channels[0].devices = vec![Device::new(device, DeviceKind::Builtin(device.into()))];
    let Detail::Devices(chain) = build(&project, Some(TrackId(1)), None) else { panic!() };
    chain.devices.into_iter().next().unwrap().graph.unwrap()
}

fn utility_graph() -> crate::detail::detail_view::GraphBox {
    device_graph("utility")
}

#[test]
fn utility_centers_zero_db_and_toggles_bass_mono_listen() {
    let graph = utility_graph();
    let canvas = graph.canvas.as_ref().unwrap();
    let gain = graph.parameters.iter().find(|p| p.id == "gain").unwrap();
    assert_eq!(normalized(gain, false), 0.5);
    assert_eq!(value_at_share(gain, 0.25, false), -17.5);
    let pixel = 1.0 / crate::kit::widgets::PARAMETER_DRAG_PIXELS;
    assert!((value_at_share(gain, 0.5 + pixel, false) - 0.175).abs() < 1e-9);
    let [x, y, w, h] = canvas.controls.iter().find(|c| c.id == "bassMonoListen").unwrap().bounds;
    let actions = click(canvas, &graph.parameters, Pos2::new(x + w / 2., y + h / 2.));
    assert!(actions.iter().any(|a| a.params["param"] == "bassMonoListen" && a.params["value"] == 1.), "{actions:?}");
}

#[test]
fn utility_sliders_focus_on_click_and_drag_from_the_value() {
    let graph = utility_graph();
    let canvas = graph.canvas.as_ref().unwrap();
    for id in ["balance", "midSide", "bassMonoFrequency"] {
        let c = canvas.controls.iter().find(|c| c.id == id).unwrap();
        let [x, y, w, h] = c.bounds;
        let mut p = graph.parameters.iter().find(|p| p.id == id).unwrap().clone();
        let log = c.x.as_ref().unwrap().logarithmic;
        p.value = value_at_share(&p, 0.65, log);
        let parameters = std::slice::from_ref(&p);
        let start = Pos2::new(x + w * 0.1, y + h / 2.);
        let actions = click(canvas, parameters, start);
        assert!(!actions.iter().any(|a| a.id == "device.setParam"), "{id}: {actions:?}");
        let mut events = vec![vec![egui::Event::PointerMoved(start)], press(start, true)];
        events.push(vec![egui::Event::PointerMoved(start + Vec2::new(w * 0.2, 0.))]);
        let edits = frames(canvas, Vec2::from(canvas.size), parameters, events);
        let moved = last_value(&edits).unwrap();
        assert!((normalized_value(&p, moved, log) - 0.85).abs() < 1e-6, "{id}: {edits:?}");
        let reset = pointer_gesture_with_clicks(canvas, parameters, start, None, 2);
        assert_eq!(last_value(&reset), Some(p.default), "{id}: {reset:?}");
    }
}

#[test]
fn utility_balance_and_mid_side_round_half_steps_like_the_arrow_keys() {
    let mut graph = utility_graph();
    let canvas = graph.canvas.as_ref().unwrap();
    graph.parameters.iter_mut().find(|p| p.id == "balance").unwrap().value = 0.005;
    for (stored, expected) in [
        (-1., "-100%"),
        (-0.5155, "-51.6%"),
        (-0.515, "-51.5%"),
        (0., "0%"),
        (0.0015, "0.2%"),
        (0.5, "50%"),
        (1., "100%"),
    ] {
        graph.parameters.iter_mut().find(|p| p.id == "midSide").unwrap().value = stored;
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::from(canvas.size)),
                canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &graph.parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt::at(0),
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.contains(&expected), "{expected}: {texts:?}");
        assert!(texts.contains(&"C"), "half a Balance unit still rounds to center: {texts:?}");
    }
}

#[test]
fn utility_arrows_start_from_the_readout_after_a_continuous_edit_and_clamp_at_the_ends() {
    let graph = utility_graph();
    let canvas = graph.canvas.as_ref().unwrap();
    for (id, from, keypress, expected) in [
        ("balance", 0.023, egui::Key::ArrowRight, 0.07),
        ("balance", 0.005, egui::Key::ArrowRight, 0.05),
        ("balance", 0.125, egui::Key::ArrowRight, 0.17),
        ("balance", -0.981, egui::Key::ArrowLeft, -1.),
        ("midSide", -0.5155, egui::Key::ArrowRight, -0.506),
        ("midSide", 0.0015, egui::Key::ArrowRight, 0.012),
        ("midSide", -0.515, egui::Key::ArrowRight, -0.505),
        ("midSide", 0.999, egui::Key::ArrowUp, 1.),
        ("bassMonoFrequency", 120.28, egui::Key::ArrowDown, 115.),
        ("bassMonoFrequency", 52.3, egui::Key::ArrowDown, 50.),
        ("width", 1.034, egui::Key::ArrowUp, 1.08),
    ] {
        let c = canvas.controls.iter().find(|c| c.id == id).unwrap();
        let [x, y, w, h] = c.bounds;
        let mut p = graph.parameters.iter().find(|p| p.id == id).unwrap().clone();
        p.value = from;
        let mut events = click_to_focus(Pos2::new(x + w * 0.5, y + h * 0.5));
        events.push(key(keypress));
        let actions = frames(canvas, canvas.size.into(), &[p], events);
        assert_eq!(last_value(&actions), Some(expected), "{id} from {from}");
    }
}

fn assert_drags_stop_at_default(label: &str, canvas: &Arc<DeviceUi>, parameters: &[GraphParameter], ids: &[&str]) {
    let size = Vec2::from(canvas.size);
    for id in ids {
        let control = canvas.controls.iter().find(|c| c.id == *id).unwrap_or_else(|| panic!("{label} {id}"));
        let binding = control.x.as_ref().or(control.y.as_ref()).unwrap();
        let [x, y, w, h] = control.bounds;
        let mut p = parameters
            .iter()
            .find(|p| p.id == binding.parameter)
            .unwrap_or_else(|| panic!("{label} {id} parameter"))
            .clone();
        let default = normalized_value(&p, p.default, binding.logarithmic);
        let slider = control.gesture == UiGesture::Slide;
        let travel = if slider { f64::from(w) } else { crate::kit::widgets::PARAMETER_DRAG_PIXELS };
        let direction = if slider { Vec2::X } else { -Vec2::Y };
        let center = Pos2::new(x + w * if slider { default as f32 } else { 0.5 }, y + h / 2.);
        for sign in [-1., 1.] {
            p.value = value_at_share(&p, default - sign * 12. / travel, binding.logarithmic);
            let start = if slider { center - direction * (sign as f32 * 12.) } else { center };
            let at = |distance| start + direction * (sign as f32 * distance);
            // Start twelve points away, come within one, then continue one point at a time.
            let mut events = vec![vec![egui::Event::PointerMoved(start)], press(start, true)];
            for distance in 11..=18 {
                events.push(vec![egui::Event::PointerMoved(at(distance as f32))]);
            }
            let mut shown_parameters: Vec<GraphParameter> =
                parameters.iter().filter(|q| q.id.starts_with('#')).cloned().collect();
            shown_parameters.push(p.clone());
            let edits = frames(canvas, size, &shown_parameters, events);
            let values: Vec<_> =
                edits.iter().filter(|a| a.params["param"] == p.id).filter_map(|a| a.params["value"].as_f64()).collect();
            assert_eq!(values.first(), Some(&p.default), "{label} {id}: {values:?}");
            assert_eq!(values.get(2), Some(&p.default), "{label} {id}: {values:?}");
            assert!((values.last().unwrap() - p.default) * sign > 0., "{label} {id}: {values:?}");

            // Released on the default, the value stays there.
            let release = vec![
                vec![egui::Event::PointerMoved(start)],
                press(start, true),
                vec![egui::Event::PointerMoved(at(12.0))],
                vec![egui::Event::PointerButton {
                    pos: at(12.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
                vec![],
            ];
            let ctx = egui::Context::default();
            let device_at = crate::detail::detail_view::DeviceAt::at(0);
            let mut run_parameters = shown_parameters.clone();
            let mut current = p.clone();
            current.value = value_at_share(&p, default - sign * 12. / travel, binding.logarithmic);
            let mut actions = Vec::new();
            for events in release {
                if let Some(last) = run_parameters.last_mut() {
                    *last = current.clone();
                }
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size + Vec2::splat(12.0))),
                    events,
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    show(
                        ui,
                        Rect::from_min_size(Pos2::ZERO, size),
                        canvas,
                        &crate::detail::device_widgets::PanelState::none(),
                        &run_parameters,
                        TrackId(1),
                        &device_at,
                        &mut actions,
                    );
                });
                output.textures_delta.clear();
                if let Some(value) = actions.last().and_then(|a| a.params["value"].as_f64()) {
                    current.value = value;
                }
            }
            assert_eq!(current.value, p.default, "{label} {id} released at default: {actions:?}");
        }
    }
}

fn assert_shift_drag_beside_default(label: &str, canvas: &Arc<DeviceUi>, parameters: &[GraphParameter], ids: &[&str]) {
    let size = Vec2::from(canvas.size);
    for id in ids {
        let control = canvas.controls.iter().find(|c| c.id == *id).unwrap_or_else(|| panic!("{label} {id}"));
        let binding = control.x.as_ref().or(control.y.as_ref()).unwrap();
        let [x, y, w, h] = control.bounds;
        let p =
            parameters.iter().find(|p| p.id == binding.parameter).unwrap_or_else(|| panic!("{label} {id} parameter"));
        let start = Pos2::new(x + w / 2., y + h / 2.);
        let slider = control.gesture == UiGesture::Slide;
        let delta = if slider { Vec2::X } else { -Vec2::Y };
        let events = vec![
            vec![egui::Event::PointerMoved(start)],
            press(start, true),
            vec![egui::Event::ModifiersChanged(egui::Modifiers::SHIFT), egui::Event::PointerMoved(start + delta * 10.)],
        ];
        let mut shown_parameters: Vec<GraphParameter> =
            parameters.iter().filter(|q| q.id.starts_with('#')).cloned().collect();
        shown_parameters.push(p.clone());
        let edits = frames(canvas, size, &shown_parameters, events);
        let travel = if slider { f64::from(w) } else { crate::kit::widgets::PARAMETER_DRAG_PIXELS };
        let expected = value_at_share(p, normalized(p, binding.logarithmic) + 1. / travel, binding.logarithmic);
        assert!((last_value(&edits).unwrap() - expected).abs() < 1e-6, "{label} {id}: {edits:?}");
    }
}

#[test]
fn utility_drags_stop_at_the_exact_default_and_can_move_past_it() {
    let graph = utility_graph();
    let canvas = graph.canvas.as_ref().unwrap();
    assert_drags_stop_at_default(
        "utility",
        canvas,
        &graph.parameters,
        &["balance", "midSide", "gain", "width", "balanceValue", "midSideValue", "bassMonoFrequency"],
    );
}

#[test]
fn utility_shift_drag_can_set_a_value_right_beside_the_default() {
    let graph = utility_graph();
    let canvas = graph.canvas.as_ref().unwrap();
    assert_shift_drag_beside_default("utility", canvas, &graph.parameters, &["balance", "midSide", "gain", "width"]);
}

#[test]
fn lion_feedback_note_shows_the_full_six_octave_range() {
    let graph = device_graph("lion");
    let mut note = graph.parameters.iter().find(|p| p.id == "feedbackNote").unwrap().clone();
    assert_eq!((note.min, note.max), (12.0, 84.0));
    for canvas in [graph.canvas.as_ref().unwrap(), graph.expanded.as_ref().unwrap()] {
        let control = canvas.controls.iter().find(|c| c.id == note.id).unwrap();
        let drawings = control.drawings_with_palette(&widget_palette());
        assert!(matches!(shown_format(control, &drawings, &graph.parameters), ShownFormat::Format(TextFormat::Key)));
    }
    for (key, name) in [(note.min, "C-1"), (53.0, "F2"), (note.max, "C5")] {
        note.value = key;
        assert_eq!(key_text(key), name);
        assert_eq!(spoken_value(&note), format!("{}: {name}", note.name));
    }
}

#[test]
fn lion_controls_stop_at_their_defaults_and_dry_wet_reaches_both_ends() {
    let graph = device_graph("lion");
    let expanded = graph.expanded.as_ref().expect("Lion expanded panel");
    assert_drags_stop_at_default("lion", expanded, &graph.parameters, &["drive", "toneFrequency", "feedbackWidth"]);
    assert_shift_drag_beside_default("lion", expanded, &graph.parameters, &["drive", "toneFrequency", "feedbackWidth"]);
    let mut matrix_parameters = graph.parameters.clone();
    matrix_parameters.push(GraphParameter::host_value(crate::detail::detail_view::SAVED_PAGE_ID, 4.0));
    assert_drags_stop_at_default("lion matrix", expanded, &matrix_parameters, &["modInputLfo1"]);
    assert_shift_drag_beside_default("lion matrix", expanded, &matrix_parameters, &["modInputLfo1"]);

    let compact = graph.canvas.as_ref().expect("Lion compact panel");
    let mix = compact.controls.iter().find(|c| c.id == "mix").expect("Dry/Wet");
    let [x, y, w, h] = mix.bounds;
    let start = Pos2::new(x + w / 2., y + h / 2.);
    let mut p = graph.parameters.iter().find(|p| p.id == "mix").unwrap().clone();
    p.value = 0.5;
    let size = Vec2::from(compact.size);
    let down = vec![
        vec![egui::Event::PointerMoved(start)],
        press(start, true),
        vec![egui::Event::PointerMoved(start + Vec2::new(0., 2_000.))],
    ];
    let edits = frames(compact, size, std::slice::from_ref(&p), down);
    assert_eq!(last_value(&edits), Some(p.min), "Dry/Wet reaches 0");
    let up = vec![
        vec![egui::Event::PointerMoved(start)],
        press(start, true),
        vec![egui::Event::PointerMoved(start - Vec2::new(0., 2_000.))],
    ];
    let edits = frames(compact, size, std::slice::from_ref(&p), up);
    assert_eq!(last_value(&edits), Some(p.max), "Dry/Wet reaches 100 %");
}

#[test]
fn utility_captions_and_readouts_do_not_position_the_sliders() {
    let panel = suhina_device_registry::panel("utility").unwrap();
    let canvas = panel.ui.as_ref().unwrap();
    let parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    for (id, y, input, expected) in [
        ("balance", 41., "-30", -0.3),
        ("midSide", 86., "50", 0.5),
        ("midSide", 86., "-51.5", -0.515),
        ("midSide", 86., "-51,5", -0.515),
    ] {
        for x in [103., 157.] {
            let actions = click(canvas, &parameters, Pos2::new(x, y));
            assert!(!actions.iter().any(|a| a.id == "device.setParam"), "{id} at {x}: {actions:?}");
        }
        let [x, top, w, h] = canvas.controls.iter().find(|c| c.id == id).unwrap().bounds;
        for at in [Pos2::new(157., y), Pos2::new(x + w / 2., top + h / 2.)] {
            let mut events = click_to_focus(at);
            events.push(vec![egui::Event::Text(input.into())]);
            events.push(key(egui::Key::Enter));
            let actions = frames(canvas, Vec2::from(canvas.size), &parameters, events);
            assert!(
                actions.iter().any(|a| a.params["param"] == id && a.params["value"] == expected),
                "{at:?}: {actions:?}"
            );
        }
    }
}

#[test]
fn gain_drags_and_arrow_keys_leave_silence() {
    for (device, id) in [("utility", "gain"), ("subtractive", "osc1_gain"), ("subtractive", "volume")] {
        let info = suhina_device_registry::info(device).unwrap();
        let shape = info.params[info.param_index(id).unwrap()].shape();
        let mut gain = GraphParameter {
            min: shape.min,
            max: shape.max,
            default: shape.default,
            value: shape.min,
            travel: ParameterTravel::from_shape(shape),
            ..parameter(id, false)
        };
        let mut canvas = one_control([60., 60.], false, None, UiGesture::Drag, UiBinding::new(id));
        let c = &mut Arc::make_mut(&mut canvas).controls[0];
        c.y = c.x.take();
        let step = |p: &GraphParameter, arrow| {
            let mut events = click_to_focus(Pos2::new(30., 30.));
            events.push(key(arrow));
            last_value(&frames(&canvas, Vec2::splat(60.), std::slice::from_ref(p), events)).unwrap()
        };
        let first = step(&gain, egui::Key::ArrowUp);
        assert!((first - gain.min - 0.1).abs() < 1e-6, "{device} {id} stepped to {first}");
        gain.value = first;
        assert!(step(&gain, egui::Key::ArrowUp) > first);
        assert_eq!(step(&gain, egui::Key::ArrowDown), gain.min);
        gain.value = gain.min;
        slow_drag(&canvas, std::slice::from_mut(&mut gain), 60);
        assert!(gain.value > gain.min, "{device} {id} did not move");
    }
}

#[test]
fn a_gain_draw_bar_and_envelope_edit_their_displayed_travel() {
    let (canvas, mut parameters) = bars();
    parameters[0] =
        GraphParameter { min: -70., max: 35., value: 0., travel: ParameterTravel::Gain, ..parameter("a", false) };
    let mut events = click_to_focus(Pos2::new(12., 50.));
    events.push(key(egui::Key::ArrowUp));
    let edits = frames(&canvas, Vec2::splat(100.), &parameters, events);
    let values: Vec<_> =
        edits.iter().filter(|a| a.params["param"] == "a").filter_map(|a| a.params["value"].as_f64()).collect();
    assert_eq!(values.first(), Some(&0.0), "{values:?}");
    assert!((values.last().unwrap() - 0.7).abs() < 1e-6, "{values:?}");

    let size = Vec2::new(300., 116.);
    let widget =
        Widget::Envelope { attack: "b".into(), decay: "c".into(), level: "a".into(), release: Some("d".into()) };
    let canvas = one_control(size.into(), false, Some(widget), UiGesture::Drag, UiBinding::new("a"));
    let plot = EnvelopePlot::new(Rect::from_min_size(Pos2::ZERO, size), [0.5; 4], 3., true);
    let mut events = click_to_focus(plot.points[3]);
    events.push(key(egui::Key::ArrowUp));
    let edits = frames(&canvas, size, &parameters, events);
    assert!((last_value(&edits).unwrap() - 0.7).abs() < 1e-6, "{edits:?}");
}

#[test]
fn slow_drag_on_an_integer_control_adds_up_across_frames() {
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 60.0],
        controls: vec![CustomControl {
            active_when: None,
            widget: None,
            visible_when: None,
            id: "feedback".into(),
            name: "Feedback".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 40.0, 40.0],
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("feedback")),
            drawing: vec![],
        }],

        ..Default::default()
    });
    let mut parameters = vec![GraphParameter {
        control: suhina_device_sdk::ParameterControl::Integer,
        travel: ParameterTravel::Integer,
        max: 7.0,
        value: 0.0,
        ..parameter("feedback", false)
    }];
    slow_drag(&canvas, &mut parameters, 40);
    assert!(parameters[0].value >= 1.0, "a slow drag must move an integer control, got {}", parameters[0].value);
}

fn slow_drag(canvas: &Arc<DeviceUi>, parameters: &mut [GraphParameter], pixels: i32) {
    let ctx = egui::Context::default();
    let start = Pos2::new(20., 20.);
    let mut frames = vec![(start, None), (start, Some(true))];
    frames.extend((1..=pixels).map(|i| (start - Vec2::new(0., i as f32), None)));
    frames.push((start - Vec2::new(0., pixels as f32), Some(false)));
    for (position, pressed) in frames {
        let mut events = vec![egui::Event::PointerMoved(position)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(72., 72.))),
                events,
                ..Default::default()
            },
            |ui| {
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(60., 60.)),
                    canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    parameters,
                    TrackId(1),
                    &crate::detail::detail_view::DeviceAt(vec![0]),
                    &mut actions,
                )
            },
        );
        output.textures_delta.clear();
        // Feed each edit back as the device would on the next frame.
        if let Some(value) = actions.iter().filter_map(|a| a.params["value"].as_f64()).next_back() {
            parameters[0].value = parameters[0].shape().clamp(value);
        }
    }
}

#[test]
fn two_axis_integer_drag_keeps_a_position_per_axis() {
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 60.0],
        controls: vec![CustomControl {
            active_when: None,
            widget: None,
            visible_when: None,
            id: "xy".into(),
            name: "XY".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 40.0, 40.0],
            gesture: UiGesture::Drag,
            x: Some(UiBinding::new("a")),
            y: Some(UiBinding::new("b")),
            drawing: vec![],
        }],

        ..Default::default()
    });
    let mut parameters = vec![
        GraphParameter {
            control: suhina_device_sdk::ParameterControl::Integer,
            max: 7.0,
            value: 5.0,
            ..parameter("a", false)
        },
        GraphParameter {
            control: suhina_device_sdk::ParameterControl::Integer,
            max: 7.0,
            value: 0.0,
            ..parameter("b", false)
        },
    ];
    let ctx = egui::Context::default();
    let start = Pos2::new(20., 20.);
    let mut frames = vec![(start, None), (start, Some(true))];
    frames.extend((1..=12).map(|i| (start + Vec2::new(i as f32, 0.), None)));
    frames.push((start + Vec2::new(12., 0.), Some(false)));
    for (position, pressed) in frames {
        let mut events = vec![egui::Event::PointerMoved(position)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(72., 72.))),
                events,
                ..Default::default()
            },
            |ui| {
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(60., 60.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &crate::detail::detail_view::DeviceAt(vec![0]),
                    &mut actions,
                )
            },
        );
        output.textures_delta.clear();
        for action in &actions {
            let id = action.params["param"].as_str().unwrap_or_default();
            if let (Some(value), Some(p)) =
                (action.params["value"].as_f64(), parameters.iter_mut().find(|p| p.id == id))
            {
                p.value = value.round();
            }
        }
    }
    assert!(parameters[0].value >= 5.0, "x must not read y's position, got {}", parameters[0].value);
    assert_eq!(parameters[1].value, 0.0);
}
#[test]
fn idle_log_control_does_not_emit_edits_and_xy_click_is_one_gesture() {
    let ctx = egui::Context::default();
    let canvas = Arc::new(DeviceUi {
        size: [160.0, 160.0],
        controls: vec![CustomControl {
            active_when: None,
            widget: None,
            visible_when: None,
            id: "xy".into(),
            name: "XY".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 100.0, 100.0],
            gesture: UiGesture::Position,
            x: Some(UiBinding { parameter: "x".into(), logarithmic: true, drag_scale: 1. }),
            y: Some(UiBinding::new("y")),
            drawing: vec![],
        }],
        ..Default::default()
    });
    let params = [parameter("x", true), parameter("y", false)];
    let mut actions = Vec::new();
    let mut frame = |events| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::splat(160.0)),
                &canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &params,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut actions,
            )
        });
        output.textures_delta.clear();
    };
    frame(vec![]);
    frame(vec![
        egui::Event::PointerMoved(Pos2::new(75.0, 25.0)),
        egui::Event::PointerButton {
            pos: Pos2::new(75.0, 25.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        },
    ]);
    frame(vec![egui::Event::PointerButton {
        pos: Pos2::new(75.0, 25.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    assert_eq!(actions.len(), 2);
    // Both axes in one gesture, so the click is one undo step.
    assert!(actions[0].params["gesture"].is_string());
    assert_eq!(actions[0].params["gesture"], actions[1].params["gesture"]);
    assert_eq!(actions[0].params["gesture"], "xy");
    assert!((actions[0].params["value"].as_f64().unwrap() - 3556.5588).abs() < 0.1);
    assert_eq!(actions[1].params["value"], 0.75);
}

#[test]
fn built_in_widget_colors_follow_the_active_theme_and_refresh_the_cache() {
    let context = egui::Context::default();
    let canvas = Arc::new(DeviceUi {
        controls: vec![CustomControl {
            active_when: None,
            widget: Some(Widget::Button { label: "On".into(), off_label: None, indicator: false }),
            id: "on".into(),
            name: "On".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 40.0, 12.0],
            visible_when: None,
            gesture: UiGesture::Toggle,
            x: Some(UiBinding::new("enabled")),
            y: None,
            drawing: Vec::new(),
        }],
        ..DeviceUi::default()
    });
    // The canvas reads its colors from the sheet, whose variables the color map sets: in a frame.
    let images = |context: &egui::Context, canvas: &Arc<DeviceUi>| {
        let mut loaded = None;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let _frame = crate::kit::native_css::frame(ui);
            loaded = Some(images(ui.ctx(), canvas));
        });
        output.textures_delta.clear();
        loaded.unwrap()
    };
    crate::kit::theme::use_colors(&context, &crate::kit::theme::Colors::new());
    let dark_loaded = images(&context, &canvas);
    let accent = Color32::from_rgb(12, 34, 56);
    crate::kit::theme::use_colors(&context, &[("accent".to_owned(), accent)].into());
    let alternate_loaded = images(&context, &canvas);
    assert!(!Arc::ptr_eq(&dark_loaded, &alternate_loaded));
    assert!(
        alternate_loaded.controls[0]
            .iter()
            .any(|draw| matches!(draw, Draw::Rect { color, .. } if *color == [12, 34, 56, 255]))
    );
    let delay = Arc::new(super::delay_example::build().unwrap().ui.unwrap());
    let themed = images(&context, &delay);
    let cutoff = delay.controls.iter().position(|c| c.id == "cutoff").unwrap();
    assert!(themed.controls[cutoff].iter().any(|draw| matches!(
        draw, Draw::Text { color, .. } if *color == rgba(crate::kit::theme::studio("text-primary"))
    )));
    let button = delay.controls.iter().position(|c| matches!(c.widget, Some(Widget::Button { .. }))).unwrap();
    assert!(themed.controls[button].iter().any(|draw| matches!(
        draw, Draw::Rect { color, .. } if *color == rgba(accent)
    )));
    crate::kit::theme::use_colors(&context, &crate::kit::theme::Colors::new());
}

#[test]
fn default_canvas_background_follows_the_theme_and_authored_background_stays_fixed() {
    let context = egui::Context::default();
    let panel = Color32::from_rgb(11, 22, 33);
    crate::kit::theme::use_colors(&context, &[("panel-background".to_owned(), panel)].into());
    let default = Arc::new(DeviceUi::default());
    let authored = Arc::new(DeviceUi { background: [44, 55, 66, 255], ..DeviceUi::default() });
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        // The canvas reads its colors from the sheet, whose variables the color map sets.
        let _frame = crate::kit::native_css::frame(ui);
        let mut actions = Vec::new();
        for (x, canvas) in [(8.0, &default), (56.0, &authored)] {
            show(
                ui,
                Rect::from_min_size(Pos2::new(x, 8.0), Vec2::splat(40.0)),
                canvas,
                &crate::detail::device_widgets::PanelState::none(),
                &[],
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut actions,
            );
        }
    });
    assert!(output.shapes.iter().any(|shape| matches!(
        &shape.shape,
        egui::Shape::Rect(rect) if rect.fill == panel
    )));
    assert!(output.shapes.iter().any(|shape| matches!(
        &shape.shape,
        egui::Shape::Rect(rect) if rect.fill == Color32::from_rgb(44, 55, 66)
    )));
    output.textures_delta.clear();
    crate::kit::theme::use_colors(&context, &crate::kit::theme::Colors::new());
}
#[test]
fn a_negative_that_rounds_to_zero_shows_no_minus_sign() {
    assert_eq!(fixed(-0.0, 1), "0.0");
    assert_eq!(fixed(-0.004, 2), "0.00");
    assert_eq!(fixed(-0.4, 0), "0");
    assert_eq!(fixed(-0.6, 0), "-1");
    assert_eq!(fixed(-12.5, 1), "-12.5");
}

/// A canvas of `size` with one control over all of it, on the parameter `id`.
fn one_control(
    size: [f32; 2],
    strip: bool,
    widget: Option<Widget>,
    gesture: UiGesture,
    binding: UiBinding,
) -> Arc<DeviceUi> {
    Arc::new(DeviceUi {
        size,
        strip,
        controls: vec![CustomControl {
            active_when: None,
            widget,
            visible_when: None,
            id: "control".into(),
            name: "Control".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, size[0], size[1]],
            gesture,
            x: Some(binding),
            y: None,
            drawing: vec![],
        }],
        ..DeviceUi::default()
    })
}

/// Shows `canvas` over `size`, a frame for each list of events, and returns what it dispatched.
fn frames(
    canvas: &Arc<DeviceUi>,
    size: Vec2,
    parameters: &[GraphParameter],
    frames: Vec<Vec<egui::Event>>,
) -> Vec<Action> {
    let ctx = egui::Context::default();
    let at = crate::detail::detail_view::DeviceAt::at(0);
    let mut actions = Vec::new();
    for events in frames {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size + Vec2::splat(12.0))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, size),
                canvas,
                &crate::detail::device_widgets::PanelState::none(),
                parameters,
                TrackId(1),
                &at,
                &mut actions,
            )
        });
        output.textures_delta.clear();
    }
    actions
}

fn press(position: Pos2, pressed: bool) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(position),
        egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        },
    ]
}

fn key(key: egui::Key) -> Vec<egui::Event> {
    vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]
}

/// A click at `position` that gives the control there the focus, and two frames for it to settle.
fn click_to_focus(position: Pos2) -> Vec<Vec<egui::Event>> {
    vec![vec![egui::Event::PointerMoved(position)], press(position, true), press(position, false), vec![], vec![]]
}

fn handle_widget() -> Option<Widget> {
    Some(Widget::Handle {
        color: [255, 255, 255, 255],
        span: None,
        offset: None,
        dot: false,
        relative: false,
        hollow: false,
    })
}

#[test]
fn a_handles_offset_moves_where_it_is_grabbed() {
    let mut canvas = one_control([400.0, 100.0], false, handle_widget(), UiGesture::Position, UiBinding::new("level"));
    let control = &mut Arc::make_mut(&mut canvas).controls[0];
    control.bounds = [0.0, 0.0, 200.0, 100.0];
    control.widget = Some(Widget::Handle {
        color: [255, 255, 255, 255],
        span: None,
        offset: Some(100.0.into()),
        dot: false,
        relative: false,
        hollow: false,
    });
    // At half its travel, a handle over 0..200 moved by 100 is at 200, and 300 is its 1.0.
    let (grab, to) = (Pos2::new(200.0, 50.0), Pos2::new(250.0, 50.0));
    let events = vec![
        vec![egui::Event::PointerMoved(grab)],
        press(grab, true),
        vec![egui::Event::PointerMoved(to)],
        press(to, false),
    ];
    let actions = frames(&canvas, Vec2::new(400.0, 100.0), &[parameter("level", false)], events);
    let value = last_value(&actions).expect("the handle was dragged");
    assert!((value - 0.75).abs() < 0.01, "{value}");
}

#[test]
fn a_relative_handle_moves_by_the_pointers_travel_and_not_to_it() {
    let mut canvas = one_control([400.0, 100.0], false, handle_widget(), UiGesture::Position, UiBinding::new("level"));
    let control = &mut Arc::make_mut(&mut canvas).controls[0];
    control.bounds = [0.0, 0.0, 200.0, 100.0];
    control.widget = Some(Widget::Handle {
        color: [255, 255, 255, 255],
        span: None,
        offset: None,
        dot: false,
        relative: true,
        hollow: false,
    });
    // Grabbed at its value, half way, and moved a quarter of its bounds: a quarter of the range on.
    let (grab, to) = (Pos2::new(100.0, 50.0), Pos2::new(150.0, 50.0));
    let events = vec![
        vec![egui::Event::PointerMoved(grab)],
        press(grab, true),
        vec![egui::Event::PointerMoved(Pos2::new(125.0, 50.0))],
        vec![egui::Event::PointerMoved(to)],
        press(to, false),
    ];
    let actions = frames(&canvas, Vec2::new(400.0, 100.0), &[parameter("level", false)], events);
    let value = last_value(&actions).expect("the handle was dragged");
    assert!((value - 0.75).abs() < 0.01, "{value}");
}

#[test]
fn a_panel_reads_the_clock_and_its_parameters_by_name() {
    let parameters = [parameter("level", false)];
    let values = Values { time: 2.5, ..Values::new(&parameters) };
    assert_eq!(values.read(suhina_device_sdk::ui::TIME_ID, false, false), 2.5);
    assert_eq!(values.read("level", false, false), parameters[0].value);
    assert_eq!(values.read("nothing", false, false), 0.0);
}

#[test]
fn a_point_moves_both_its_parameters_as_one_gesture() {
    let mut canvas = one_control([200.0, 100.0], false, handle_widget(), UiGesture::Position, UiBinding::new("a"));
    let control = &mut Arc::make_mut(&mut canvas).controls[0];
    control.bounds = [0.0, 0.0, 200.0, 100.0];
    control.y = Some(UiBinding::new("b"));
    let (grab, to) = (Pos2::new(100.0, 50.0), Pos2::new(150.0, 25.0));
    let events = vec![
        vec![egui::Event::PointerMoved(grab)],
        press(grab, true),
        vec![egui::Event::PointerMoved(to)],
        press(to, false),
    ];
    let parameters = [parameter("a", false), parameter("b", false)];
    let actions = frames(&canvas, Vec2::new(200.0, 100.0), &parameters, events);
    let last_of = |id: &str| {
        actions
            .iter()
            .rev()
            .find(|a| a.params["param"] == id)
            .map(|a| (a.params["value"].as_f64(), a.params["gesture"].clone()))
    };
    let (a, gesture_a) = last_of("a").expect("the point moved along x");
    let (b, gesture_b) = last_of("b").expect("the point moved along y");
    assert!((a.unwrap_or(0.0) - 0.75).abs() < 0.01, "{a:?}");
    assert!((b.unwrap_or(0.0) - 0.75).abs() < 0.01, "{b:?}");
    assert_eq!(gesture_a, gesture_b);
}

#[test]
fn a_negative_drag_scale_runs_a_handles_travel_the_other_way() {
    let binding = UiBinding { drag_scale: -1.0, ..UiBinding::new("level") };
    let mut canvas = one_control([200.0, 100.0], false, handle_widget(), UiGesture::Position, binding);
    Arc::make_mut(&mut canvas).controls[0].bounds = [0.0, 0.0, 200.0, 100.0];
    let (grab, to) = (Pos2::new(100.0, 50.0), Pos2::new(50.0, 50.0));
    let events = vec![
        vec![egui::Event::PointerMoved(grab)],
        press(grab, true),
        vec![egui::Event::PointerMoved(to)],
        press(to, false),
    ];
    let actions = frames(&canvas, Vec2::new(200.0, 100.0), &[parameter("level", false)], events);
    let value = last_value(&actions).expect("the handle was dragged");
    assert!((value - 0.75).abs() < 0.01, "{value}");
}

/// Four bars 25 wide over partials `a` to `d`, with `wave` for the X binding of each.
fn bars() -> (Arc<DeviceUi>, Vec<GraphParameter>) {
    let mut canvas = one_control([100.0, 100.0], false, None, UiGesture::Draw(3), UiBinding::new("a"));
    let template = canvas.controls[0].clone();
    Arc::make_mut(&mut canvas).controls = ["a", "b", "c", "d"]
        .iter()
        .enumerate()
        .map(|(i, id)| CustomControl {
            id: format!("bar_{id}"),
            bounds: [i as f32 * 25.0, 0.0, 25.0, 100.0],
            x: Some(UiBinding::new("wave")),
            y: Some(UiBinding::new(*id)),
            ..template.clone()
        })
        .collect();
    let mut parameters: Vec<GraphParameter> = ["a", "b", "c", "d"].iter().map(|id| parameter(id, false)).collect();
    parameters.push(GraphParameter { min: 0.0, max: 3.0, value: 0.0, ..parameter("wave", false) });
    (canvas, parameters)
}

#[test]
fn dragging_across_bars_draws_each_of_them_as_one_undo_step() {
    let (canvas, parameters) = bars();
    let (from, to) = (Pos2::new(5.0, 25.0), Pos2::new(95.0, 75.0));
    let events = vec![
        vec![egui::Event::PointerMoved(from)],
        press(from, true),
        vec![egui::Event::PointerMoved(to)],
        press(to, false),
        vec![],
    ];
    let actions = frames(&canvas, Vec2::splat(100.0), &parameters, events);
    // What the stroke set last on each bar.
    let value_of =
        |id: &str| actions.iter().rev().find(|a| a.params["param"] == id).and_then(|a| a.params["value"].as_f64());
    // A straight line from the press to the release, read at each bar's middle: the fast drag
    // leaves no bar out.
    assert!(value_of("a").is_some_and(|v| v > 0.6), "{actions:?}");
    assert!(value_of("b").is_some_and(|v| v > 0.5 && v < 0.75), "{actions:?}");
    assert!(value_of("c").is_some_and(|v| v > 0.25 && v < 0.5), "{actions:?}");
    assert!(value_of("d").is_some_and(|v| v < 0.4), "{actions:?}");
    assert_eq!(value_of("wave"), Some(3.0), "drawing asks for the wave that plays it");
    // One gesture, which the window ends on mouse up (#1146).
    assert!(actions.iter().all(|a| a.params["gesture"] == actions[0].params["gesture"]));
    assert!(actions.iter().all(|a| a.params.get("continuous").is_none()), "{actions:?}");
}

#[test]
fn a_click_on_a_bar_sets_only_that_bar() {
    let (canvas, parameters) = bars();
    let at = Pos2::new(30.0, 50.0);
    let events = vec![vec![egui::Event::PointerMoved(at)], press(at, true), press(at, false), vec![]];
    let actions = frames(&canvas, Vec2::splat(100.0), &parameters, events);
    assert!(actions.iter().any(|a| a.params["param"] == "b"), "{actions:?}");
    assert!(!actions.iter().any(|a| a.params["param"] == "a" || a.params["param"] == "c"), "{actions:?}");
}

#[test]
fn an_expand_button_goes_to_its_page_and_opens_the_panel() {
    let mut canvas = one_control([60.0, 60.0], false, None, UiGesture::Expand(6), UiBinding::new("page"));
    Arc::make_mut(&mut canvas).controls[0].widget =
        Some(Widget::Button { label: "%".into(), off_label: None, indicator: false });
    let page = GraphParameter { min: 0.0, max: 6.0, value: 0.0, ..parameter("page", false) };
    let at = Pos2::new(30.0, 30.0);
    let events = vec![vec![egui::Event::PointerMoved(at)], press(at, true), press(at, false), vec![]];
    let actions = frames(&canvas, Vec2::splat(60.0), &[page], events);
    assert_eq!(last_value(&actions), Some(6.0));
}

fn last_value(actions: &[Action]) -> Option<f64> {
    actions.last().and_then(|a| a.params["value"].as_f64())
}

#[test]
fn a_strip_narrower_than_its_canvas_scales_down_and_its_handles_follow() {
    let binding = UiBinding::new("level");
    let canvas = one_control([1200.0, 160.0], true, handle_widget(), UiGesture::Position, binding);
    let level = parameter("level", false);
    // The handle at half its travel is at x 300 of a strip 600 wide, not at the canvas's x 600.
    let grab = Pos2::new(300.0, 40.0);
    let to = Pos2::new(450.0, 40.0);
    let events = vec![
        vec![egui::Event::PointerMoved(grab)],
        press(grab, true),
        vec![egui::Event::PointerMoved(to)],
        press(to, false),
    ];
    let actions = frames(&canvas, Vec2::new(600.0, 80.0), &[level], events);
    let value = last_value(&actions).expect("the handle was dragged");
    assert!((value - 0.75).abs() < 0.01, "{value}");
}

#[test]
fn the_arrow_keys_move_a_focused_handle_along_its_travel() {
    let binding = UiBinding { parameter: "hz".into(), logarithmic: true, drag_scale: 1.0 };
    let canvas = one_control([400.0, 100.0], false, handle_widget(), UiGesture::Position, binding);
    let hz = parameter("hz", true);
    let size = Vec2::new(400.0, 100.0);
    // 1 kHz is ln(50) / ln(1000) of the way from 20 Hz to 20 kHz.
    let grab = Pos2::new(400.0 * (50.0_f32.ln() / 1000.0_f32.ln()), 50.0);
    let mut events = click_to_focus(grab);
    events.push(key(egui::Key::ArrowRight));
    let value = last_value(&frames(&canvas, size, std::slice::from_ref(&hz), events)).expect("the key moved it");
    // 1 % of three decades up from 1 kHz.
    assert!((value - 1_071.5).abs() < 1.0, "{value}");
    let mut events = click_to_focus(grab);
    events.push(key(egui::Key::ArrowUp));
    assert!(frames(&canvas, size, &[hz], events).is_empty(), "up is across a handle that moves sideways");
}

#[test]
fn a_negative_drag_scale_steps_a_discrete_control_the_other_way() {
    let step = |drag_scale: f32| {
        let binding = UiBinding { parameter: "count".into(), logarithmic: false, drag_scale };
        let canvas = one_control([60.0, 60.0], false, None, UiGesture::Drag, binding);
        let count = GraphParameter {
            control: suhina_device_sdk::ParameterControl::Integer,
            min: 0.0,
            max: 10.0,
            value: 5.0,
            ..parameter("count", false)
        };
        let mut events = click_to_focus(Pos2::new(30.0, 30.0));
        events.push(key(egui::Key::ArrowRight));
        last_value(&frames(&canvas, Vec2::splat(60.0), &[count], events))
    };
    assert_eq!(step(1.0), Some(6.0));
    assert_eq!(step(-1.0), Some(4.0));
}

#[test]
fn a_plot_ends_where_its_curve_leaves_the_range_and_does_not_run_along_the_edge() {
    // Falls through the bottom (100) between x 1 and 2, stays below, comes back up between 3 and 4.
    let points = [(0.0, 50.0), (1.0, 80.0), (2.0, 120.0), (3.0, 140.0), (4.0, 60.0)];
    let lines = plot_inside(&points, 0.0, 100.0);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0], vec![(0.0, 50.0), (1.0, 80.0), (1.5, 100.0)]);
    assert_eq!(lines[1], vec![(3.5, 100.0), (4.0, 60.0)]);
    assert!(plot_inside(&[(0.0, 200.0), (1.0, 300.0)], 0.0, 100.0).is_empty(), "nothing inside, nothing drawn");
}

#[test]
fn a_position_drag_hides_the_pointer_and_moves_from_where_it_was_pressed() {
    use egui::{ViewportCommand, ViewportId};
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 20.0],
        controls: vec![CustomControl {
            active_when: None,
            widget: None,
            visible_when: None,
            id: "line".into(),
            name: "Line".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 40.0, 20.0],
            gesture: UiGesture::Position,
            x: Some(UiBinding::new("a")),
            y: None,
            drawing: vec![],
        }],
        ..Default::default()
    });
    let mut parameters = vec![GraphParameter { value: 0.0, ..parameter("a", false) }];
    let ctx = egui::Context::default();
    let start = Pos2::new(10., 10.);
    let mut frames = vec![(start, None), (start, Some(true))];
    frames.extend((1..=10).map(|i| (start + Vec2::new(i as f32, 0.), None)));
    let mut commands = Vec::new();
    for (position, pressed) in frames {
        let mut events = vec![egui::Event::PointerMoved(position)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(72., 72.))),
                events,
                ..Default::default()
            },
            |ui| {
                crate::kit::widgets::release_value_drag(ui.ctx());
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(60., 20.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &crate::detail::detail_view::DeviceAt(vec![0]),
                    &mut actions,
                )
            },
        );
        output.textures_delta.clear();
        if let Some(viewport) = output.viewport_output.get(&ViewportId::ROOT) {
            commands.extend(viewport.commands.iter().cloned());
        }
        if let Some(value) = actions.iter().filter_map(|a| a.params["value"].as_f64()).next_back() {
            parameters[0].value = value;
        }
    }
    assert!(commands.contains(&ViewportCommand::CursorVisible(false)), "the drag hides the pointer: {commands:?}");
    // Pressed a quarter along the 40-point line: the value starts there and moves on with the drag.
    assert!(parameters[0].value > 0.25, "the drag moves the value from the press, got {}", parameters[0].value);
    assert!(parameters[0].value <= 0.5 + 1e-6, "no further than the pointer went, got {}", parameters[0].value);
}

/// The sample markers' color with no rule of a theme: the accent, which the base sheet gives the
/// canvas (`device-canvas`'s `accent-color`).
fn marker_color() -> Color32 {
    crate::kit::theme::studio("accent")
}

/// The pack dropdown lists a collection's capture folders under their group's name, a line
/// between groups, each row by its own name on one line; the chosen one reads `Group › Capture`
/// in the box, and a row still chooses its pack's first file.
#[test]
fn the_pack_dropdown_groups_a_collections_captures() {
    use egui_kittest::kittest::Queryable;
    let set = |name: &str, file: &str| crate::detail::device_widgets::Set {
        name: name.into(),
        files: vec![(file.into(), format!("{file} model"))],
    };
    let lists = crate::detail::device_widgets::Lists {
        models: vec![
            set("Collection / Bright", "p/Collection/Bright/a.nam"),
            set("Collection / Dark", "p/Collection/Dark/b.nam"),
            set("Solo", "p/Solo/c.nam"),
        ],
        ..crate::detail::device_widgets::Lists::default()
    };
    let canvas = Arc::new(DeviceUi {
        size: [428., 168.],
        controls: vec![CustomControl {
            active_when: None,
            id: "pack".into(),
            name: "pack".into(),
            tooltip: String::new(),
            bounds: [0., 0., 200., 20.],
            widget: Some(Widget::DeviceFiles { part: FileRowPart::Pack, what: "model".into() }),
            gesture: UiGesture::Drag,
            x: None,
            y: None,
            drawing: vec![],
            visible_when: None,
        }],
        ..Default::default()
    });
    let draw = |ui: &mut egui::Ui, state: &mut (Vec<Action>, String)| {
        crate::kit::theme::install(ui.ctx());
        let panel_state = crate::detail::device_widgets::PanelState {
            device: suhina_engine::model::DeviceId::NONE,
            name: "NAM Amp Modeler".into(),
            enabled: true,
            file: &state.1,
            lists: Some(&lists),
            mapping: None,
            modulated: &[],
            lfo_slots: &[],
            builtin: None,
            expanded: false,
        };
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(428., 168.)),
            &canvas,
            &panel_state,
            &[],
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut state.0,
        );
    };
    let mut harness = egui_kittest::Harness::builder()
        .allow_missing_glyphs()
        .with_size(Vec2::new(428., 168.))
        .build_ui_state(draw, (Vec::new(), "p/Collection/Dark/b.nam".to_owned()));
    harness.run_steps(2);
    // The box's text, as the frame paints it.
    let ctx = egui::Context::default();
    let mut state = (Vec::new(), "p/Collection/Dark/b.nam".to_owned());
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| draw(ui, &mut state));
    output.textures_delta.clear();
    let texts: Vec<String> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("Collection › Dark")),
        "the chosen capture reads Group › Capture: {texts:?}"
    );
    harness.get_by_label("Amp Modeler: pack").click();
    harness.run();
    assert!(harness.query_by_label("Collection").is_some(), "the group's name heads its captures");
    harness.get_by_label("Amp Modeler: pack: Collection / Bright").click();
    harness.run();
    let paths: Vec<&str> = harness
        .state()
        .0
        .iter()
        .filter(|action| action.id == "device.setNamFile")
        .filter_map(|action| action.params.get("path").and_then(|p| p.as_str()))
        .collect();
    assert_eq!(paths, ["p/Collection/Bright/a.nam"], "a row chooses its pack's first file");
}

/// A dial with the device's own face (the Amp Modeler's knob) at `rect`, as the tests below draw it.
fn image_dial_canvas() -> Arc<DeviceUi> {
    let face = suhina_device_sdk::ui::ImageAsset::from_bytes(
        "face",
        include_bytes!("../../../../devices/nam-amp-modeler/panel/knob.png"),
    )
    .unwrap();
    Arc::new(DeviceUi {
        size: [60.0, 52.0],
        assets: vec![face],
        controls: vec![CustomControl {
            active_when: None,
            id: "gain".into(),
            name: "gain".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 60.0, 52.0],
            widget: Some(Widget::Dial {
                label: String::new(),
                decimals: 1,
                format: Default::default(),
                image: Some("face".into()),
                readout: None,
            }),
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("gain")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    })
}

/// One frame of `canvas` under `skin` and `colors`: its shapes, and whether a texture it uploaded
/// holds `color`.
fn drawn_with(
    canvas: &Arc<DeviceUi>,
    skin: crate::kit::skin::Skin,
    colors: &[(&str, Color32)],
    color: Color32,
) -> (Vec<egui::epaint::ClippedShape>, bool) {
    crate::kit::skin::configure(&skin);
    let ctx = egui::Context::default();
    crate::kit::theme::use_colors(&ctx, &colors.iter().map(|(n, c)| ((*n).to_owned(), *c)).collect());
    let parameters = [parameter("gain", false)];
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let _frame = crate::kit::native_css::frame(ui);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(60.0, 52.0)),
            canvas,
            &crate::detail::device_widgets::PanelState::none(),
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut Vec::new(),
        )
    });
    let painted = output.textures_delta.set.values().flat_map(|deltas| deltas.iter()).any(|delta| match &delta.image {
        egui::ImageData::Color(image) => image.pixels().contains(&color),
    });
    output.textures_delta.clear();
    crate::kit::theme::use_colors(&ctx, &crate::kit::theme::Colors::new());
    crate::kit::skin::configure(&crate::kit::skin::Skin::default());
    (output.shapes, painted)
}

/// A panel's sheet hides a control with `display: none`, so `@media (prefers-color-scheme: …)`
/// picks artwork made in a light and a dark version by the variant's declared scheme.
#[test]
fn a_panel_picks_its_light_or_dark_artwork_by_the_declared_color_scheme() {
    let artwork = |id: &str, color: [u8; 4]| CustomControl {
        active_when: None,
        id: id.into(),
        name: id.into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 60.0, 52.0],
        widget: Some(Widget::Graphic { drawing: vec![Draw::rect([0.0, 0.0, 60.0, 52.0], color)] }),
        visible_when: None,
        gesture: UiGesture::default(),
        x: None,
        y: None,
        drawing: Vec::new(),
    };
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 52.0],
        style: Some(
            "@media (prefers-color-scheme: dark) { #light-head { display: none; } } \
             @media (prefers-color-scheme: light) { #dark-head { display: none; } }"
                .into(),
        ),
        controls: vec![artwork("dark-head", [10, 20, 30, 255]), artwork("light-head", [230, 220, 210, 255])],
        ..Default::default()
    });
    let filled = |shapes: &[egui::epaint::ClippedShape], fill: Color32| {
        shapes.iter().any(|shape| match &shape.shape {
            egui::Shape::Rect(rect) => rect.fill == fill,
            egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|v| v.color == fill),
            _ => false,
        })
    };
    let (dark, light) = (Color32::from_rgb(10, 20, 30), Color32::from_rgb(230, 220, 210));
    for declared in [false, true] {
        let skin = crate::kit::skin::Skin { light: declared, ..Default::default() };
        let (shapes, _) = drawn_with(&canvas, skin, &[], Color32::TRANSPARENT);
        assert_eq!((filled(&shapes, dark), filled(&shapes, light)), (!declared, declared), "light: {declared}");
    }
}

/// A dial with the device's own face keeps it: no theme's knob artwork (`knob.body`) replaces it, since the device is styled and the theme styles only what the device
/// leaves unstyled.
#[test]
fn a_themes_knob_artwork_never_replaces_a_dials_own_face() {
    let canvas = image_dial_canvas();
    let green = Color32::from_rgb(0x12, 0xAB, 0x34);
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\"><rect width=\"20\" height=\"20\" fill=\"#12AB34\"/></svg>";
    let skin = crate::kit::skin::Skin { assets: [("knob.body".into(), svg.into())].into(), ..Default::default() };
    assert!(!drawn_with(&canvas, skin, &[], green).1, "knob.body leaves the device's face");
}

/// A canvas with one toggle button bound to `on`, styled by the panel's own `style`, drawn once
/// under a theme whose button artwork is solid red: whether the red artwork was painted, and
/// whether any shape was filled with `fill`.
fn button_drawn(style: Option<&str>, on: bool, fill: Color32) -> (bool, bool) {
    button_drawn_with(style, on, fill, &[])
}

/// [`button_drawn`] with the theme's color variables (`accent`, `text-primary` …) set.
fn button_drawn_with(style: Option<&str>, on: bool, fill: Color32, colors: &[(&str, Color32)]) -> (bool, bool) {
    let canvas = Arc::new(DeviceUi {
        size: [40.0, 20.0],
        style: style.map(str::to_owned),
        controls: vec![CustomControl {
            active_when: None,
            id: "eq".into(),
            name: "eq".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 40.0, 20.0],
            widget: Some(Widget::Button { label: "EQ".into(), off_label: None, indicator: false }),
            visible_when: None,
            gesture: UiGesture::Toggle,
            x: Some(UiBinding::new("on")),
            y: None,
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let red = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\"><rect width=\"20\" height=\"20\" fill=\"#E01020\"/></svg>";
    crate::kit::skin::configure(&crate::kit::skin::Skin {
        assets: [("button".into(), red.into())].into(),
        ..Default::default()
    });
    let ctx = egui::Context::default();
    crate::kit::theme::use_colors(&ctx, &colors.iter().map(|(name, color)| ((*name).to_owned(), *color)).collect());
    let mut toggle = parameter("on", false);
    toggle.value = if on { 1.0 } else { 0.0 };
    let parameters = [toggle];
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let _frame = crate::kit::native_css::frame(ui);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(40.0, 20.0)),
            &canvas,
            &crate::detail::device_widgets::PanelState::none(),
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut Vec::new(),
        )
    });
    crate::kit::skin::configure(&crate::kit::skin::Skin::default());
    crate::kit::theme::use_colors(&ctx, &crate::kit::theme::Colors::new());
    let artwork = output.textures_delta.set.values().flat_map(|deltas| deltas.iter()).any(|delta| match &delta.image {
        egui::ImageData::Color(image) => image.pixels().contains(&Color32::from_rgb(0xE0, 0x10, 0x20)),
    });
    output.textures_delta.clear();
    (artwork, filled(&output.shapes, fill))
}

/// Whether a shape was painted in `fill`.
fn filled(shapes: &[egui::epaint::ClippedShape], fill: Color32) -> bool {
    shapes.iter().any(|shape| match &shape.shape {
        egui::Shape::Rect(rect) => rect.fill == fill,
        egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|vertex| vertex.color == fill),
        egui::Shape::Path(path) => matches!(path.stroke.color, egui::epaint::ColorMode::Solid(color) if color == fill),
        _ => false,
    })
}

/// A button's label has its capitals centered in the button, whatever the font's line height,
/// at the SDK's size and at a size a sheet gives it (#1487 B12).
#[test]
fn a_buttons_label_sits_centered_in_the_button() {
    for style in [None, Some("button { font-size: 14px; }")] {
        let canvas = Arc::new(DeviceUi {
            size: [60.0, 52.0],
            style: style.map(str::to_owned),
            controls: vec![CustomControl {
                active_when: None,
                id: "eq".into(),
                name: "eq".into(),
                tooltip: String::new(),
                bounds: [10.0, 16.0, 40.0, 20.0],
                widget: Some(Widget::Button { label: "EQ".into(), off_label: None, indicator: false }),
                visible_when: None,
                gesture: UiGesture::Toggle,
                x: Some(UiBinding::new("gain")),
                y: None,
                drawing: Vec::new(),
            }],
            ..Default::default()
        });
        let (shapes, _) = drawn_with(&canvas, crate::kit::skin::Skin::default(), &[], Color32::TRANSPARENT);
        let (top, bottom) = shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "EQ" => Some(text),
                _ => None,
            })
            .flat_map(|text| {
                text.galley.rows.iter().flat_map(move |row| {
                    row.row.glyphs.iter().filter(|glyph| glyph.chr == 'E').map(move |glyph| {
                        let top = text.pos.y + row.pos.y + glyph.pos.y + glyph.uv_rect.offset.y;
                        (top, text.pos.y + row.pos.y + glyph.pos.y)
                    })
                })
            })
            .next()
            .expect("the label is drawn");
        let center = (top + bottom) / 2.0;
        assert!((center - 26.0).abs() <= 0.75, "{style:?}: the capitals' center {center} in a button centered at 26");
    }
}

/// `image: none` in a panel's own sheet keeps a theme's button artwork off its buttons, which
/// then draw their CSS look; `button[checked]` styles an on button's.
#[test]
fn a_panels_image_none_keeps_theme_artwork_off_its_buttons() {
    let green = Color32::from_rgb(0x12, 0xAB, 0x34);
    let blue = Color32::from_rgb(0x20, 0x40, 0xC0);
    // Unstyled, the theme's artwork is the button.
    assert!(button_drawn(None, false, green).0, "the theme's button artwork");
    let sheet = "button { image: none; background-color: #12AB34; } button[checked] { background-color: #2040C0; }";
    assert_eq!(button_drawn(Some(sheet), false, green), (false, true), "off: the panel's own look");
    assert_eq!(button_drawn(Some(sheet), true, blue), (false, true), "on: the panel's checked look");
    // A sheet that styles the button but keeps artwork leaves the theme's artwork in place.
    assert!(button_drawn(Some("button { background-color: #12AB34; }"), false, green).0);
}

/// A drawing's text takes the panel sheet's `font-size` over the theme's, so a theme with large
/// text cannot grow a device's captions past their boxes; with no panel sheet the theme's
/// applies, as before.
#[test]
fn a_panels_font_size_beats_the_themes_for_its_drawn_text() {
    let caption = |style: Option<&str>| {
        let canvas = Arc::new(DeviceUi {
            size: [60.0, 20.0],
            style: style.map(str::to_owned),
            controls: vec![CustomControl {
                active_when: None,
                id: "caption".into(),
                name: "caption".into(),
                tooltip: String::new(),
                bounds: [0.0, 0.0, 60.0, 20.0],
                widget: Some(Widget::Graphic {
                    drawing: vec![Draw::Text {
                        position: [30.0.into(), 0.0.into()],
                        text: "Gain".into(),
                        size: 9.0,
                        color: [3, 1, 1, 255],
                        parameter: None,
                        decimals: 0,
                        align: TextAlign::Center,
                        format: TextFormat::Number,
                    }],
                }),
                visible_when: None,
                gesture: UiGesture::default(),
                x: None,
                y: None,
                drawing: Vec::new(),
            }],
            ..Default::default()
        });
        let skin =
            crate::kit::skin::Skin { css: Some("device-control { font-size: 20px; }".into()), ..Default::default() };
        let (shapes, _) = drawn_with(&canvas, skin, &[], Color32::TRANSPARENT);
        shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == "Gain" => {
                text.galley.job.sections.first().map(|section| section.format.font_id.size)
            }
            _ => None,
        })
    };
    assert_eq!(caption(None), Some(20.0), "the theme's size, with no panel sheet");
    assert_eq!(caption(Some("device-control { font-size: 9px; }")), Some(9.0), "the panel's own size");
}

/// The NAM panels' own sheets parse whole: every declaration is one the engine takes.
#[test]
fn the_nam_panels_sheets_parse_without_notices() {
    for id in ["nam-amp-modeler", "nam-cab-loader"] {
        let panel = suhina_device_registry::panel(id).unwrap();
        let style = panel.ui.as_ref().and_then(|ui| ui.style.as_deref()).expect("the panel's sheet");
        let sheet = suhina_style::sheet::Sheet::parse(style).unwrap();
        assert!(sheet.notices.is_empty(), "{id}: {:?}", sheet.notices);
    }
}

/// The Amp Modeler's black head and cream labels stay; its lit buttons and knobs' arcs take the
/// theme's accent, so a blue theme gets blue there, not the device's old orange.
#[test]
fn the_amp_modelers_accent_is_the_themes() {
    let panel = suhina_device_registry::panel("nam-amp-modeler").unwrap();
    let style = panel.ui.as_ref().and_then(|ui| ui.style.as_deref()).expect("the amp's sheet");
    assert!(!style.to_ascii_lowercase().contains("#ff7840"), "the old orange is gone");
    let blue = Color32::from_rgb(0x7F, 0xB2, 0xFF);
    assert_eq!(
        button_drawn_with(Some(style), true, blue, &[("accent", blue)]),
        (false, true),
        "an on button is filled with the theme's accent"
    );
    let mut canvas = (*image_dial_canvas()).clone();
    canvas.style = Some(style.to_owned());
    let canvas = Arc::new(canvas);
    let (shapes, _) = drawn_with(&canvas, crate::kit::skin::Skin::default(), &[("accent", blue)], Color32::TRANSPARENT);
    assert!(filled(&shapes, blue), "the knob's value arc is the theme's accent");
}

/// A click maps the Cab Loader's Volume lane cell to the value, so the handle's centre must come
/// to the pointer at both ends, not stop four points short of them (a review's finding: the
/// handle travelled 26 of the cell's 34 points).
#[test]
fn the_cab_loaders_volume_handle_meets_a_click_at_the_lanes_ends() {
    let panel = suhina_device_registry::panel("nam-cab-loader").unwrap();
    let canvas = Arc::new(panel.ui.clone().expect("the cab loader has a canvas"));
    let mut parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let lane = canvas.controls.iter().find(|c| c.id == "volume").expect("the cab loader's Volume lane");
    let [left, top, width, height] = lane.bounds;
    let size = Vec2::new(canvas.size[0], canvas.size[1]);
    let at = crate::detail::detail_view::DeviceAt(vec![0]);
    let blue = Color32::from_rgb(0x7F, 0xB2, 0xFF);
    let ctx = egui::Context::default();
    crate::kit::theme::use_colors(&ctx, &[("accent".to_owned(), blue)].into());
    let render = |events: Vec<egui::Event>, parameters: &[GraphParameter], actions: &mut Vec<Action>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size + Vec2::splat(12.))),
                events,
                ..Default::default()
            },
            |ui| {
                let _frame = crate::kit::native_css::frame(ui);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, size),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    parameters,
                    TrackId(1),
                    &at,
                    actions,
                );
            },
        );
        output.textures_delta.clear();
        output.shapes
    };
    let mut actions = Vec::new();
    for (end, click_y) in [("top", top + 0.5), ("bottom", top + height - 0.5)] {
        let pointer = Pos2::new(left + width / 2.0, click_y);
        actions.clear();
        render(vec![egui::Event::PointerMoved(pointer)], &parameters, &mut actions);
        render(press(pointer, true), &parameters, &mut actions);
        render(press(pointer, false), &parameters, &mut actions);
        let value = actions
            .iter()
            .filter(|action| action.params["param"] == "volume")
            .filter_map(|action| action.params["value"].as_f64())
            .next_back()
            .unwrap_or_else(|| panic!("the {end} click changes the Volume"));
        parameters.iter_mut().find(|p| p.id == "volume").unwrap().value = value;
        let shapes = render(Vec::new(), &parameters, &mut actions);
        let handle = shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect.fill == blue
                        && (rect.rect.width() - 18.0).abs() < 0.5
                        && (rect.rect.height() - 8.0).abs() < 0.5 =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {end} click draws the Volume handle"));
        assert!(
            (handle.center().y - click_y).abs() < 0.01,
            "the {end} click at {click_y} leaves the handle's centre at {}",
            handle.center().y
        );
        assert!(
            (handle.center().x - pointer.x).abs() < 0.01,
            "the handle is not on the pointer's column: {} at {}",
            handle.center().x,
            pointer.x
        );
    }
}

/// The pointer line over the device's face takes `knob-pointer { color }` where the theme gives
/// one, rather than the ink worked out from the face (#1500).
#[test]
fn a_dials_pointer_line_takes_the_themes_knob_pointer_color() {
    let canvas = image_dial_canvas();
    let magenta = Color32::from_rgb(0xFF, 0x00, 0xFF);
    let skin = crate::kit::skin::Skin { css: Some("knob-pointer { color: #FF00FF; }".into()), ..Default::default() };
    let (shapes, _) = drawn_with(&canvas, skin, &[], Color32::TRANSPARENT);
    let line = shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::LineSegment { stroke, .. } => Some(stroke.color),
        _ => None,
    });
    assert_eq!(line, Some(magenta));
    // The panel's own sheet sets it over the theme's.
    let mut own = (*image_dial_canvas()).clone();
    own.style = Some("knob-pointer { color: #12AB34; }".into());
    let skin = crate::kit::skin::Skin { css: Some("knob-pointer { color: #FF00FF; }".into()), ..Default::default() };
    let (shapes, _) = drawn_with(&Arc::new(own), skin, &[], Color32::TRANSPARENT);
    let line = shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::LineSegment { stroke, .. } => Some(stroke.color),
        _ => None,
    });
    assert_eq!(line, Some(Color32::from_rgb(0x12, 0xAB, 0x34)), "the panel's pointer color");
}

/// A dial on a parameter in semitones steps one semitone with an arrow key and an octave with
/// Shift, whole or not (a Sampler's pitch is continuous, a Pitch effect's whole).
#[test]
fn an_arrow_steps_a_semitone_dial_by_one_and_shift_by_an_octave() {
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 60.0],
        controls: vec![CustomControl {
            id: "pitch".into(),
            name: "Pitch".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 60.0, 60.0],
            widget: Some(Widget::Dial {
                label: String::new(),
                decimals: 0,
                format: Default::default(),
                image: None,
                readout: None,
            }),
            visible_when: None,
            active_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("pitch")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let pitch = GraphParameter {
        unit: "st".into(),
        min: -48.0,
        max: 48.0,
        value: 0.0,
        default: 0.0,
        ..parameter("pitch", false)
    };
    let center = Pos2::new(30.0, 30.0);
    for (shift, wanted) in [(false, 1.0), (true, 12.0)] {
        let modifiers = if shift { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
        let mut events: Vec<(Vec<egui::Event>, egui::Modifiers)> =
            click_to_focus(center).into_iter().map(|e| (e, egui::Modifiers::NONE)).collect();
        events.push((
            vec![egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
        ));
        let ctx = egui::Context::default();
        let at = crate::detail::detail_view::DeviceAt::at(0);
        let mut actions = Vec::new();
        for (mut events, modifiers) in events {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(72.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::splat(60.0)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    std::slice::from_ref(&pitch),
                    TrackId(1),
                    &at,
                    &mut actions,
                )
            });
            output.textures_delta.clear();
        }
        assert_eq!(last_value(&actions), Some(wanted), "Shift {shift}");
    }
}

#[test]
fn a_transparent_bound_readout_stays_transparent_under_panel_text_color() {
    let mut amount = parameter("amount", false);
    amount.value = 0.2;
    let canvas = Arc::new(DeviceUi {
        size: [80.0, 30.0],
        style: Some("device-panel { color: #112233; --text-primary: #AABBCC; text-shadow: 0 1px 1px #000; }".into()),
        controls: vec![CustomControl {
            active_when: None,
            id: "amount".into(),
            name: "Amount".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 80.0, 30.0],
            widget: None,
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("amount")),
            drawing: vec![
                Draw::Value {
                    position: [40.0.into(), 4.0.into()],
                    value: UiValue::parameter("amount", false) * UiValue::from(100.0),
                    prefix: String::new(),
                    suffix: " %".into(),
                    color: [3, 1, 1, 255],
                    size: 9.0,
                    decimals: 0,
                    align: TextAlign::Center,
                },
                Draw::Text {
                    position: [40.0.into(), 4.0.into()],
                    text: String::new(),
                    color: [3, 1, 1, 0],
                    size: 9.0,
                    parameter: Some("amount".into()),
                    decimals: 0,
                    align: TextAlign::Center,
                    format: TextFormat::Percent,
                },
            ],
        }],
        ..Default::default()
    });
    let parameters = [amount];
    let mut actions = Vec::new();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let _frame = crate::kit::native_css::frame(ui);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(80.0, 30.0)),
            &canvas,
            &crate::detail::device_widgets::PanelState::none(),
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut actions,
        );
    });
    output.textures_delta.clear();
    let visible_text = |expected: &str| {
        output.shapes.iter().any(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == expected => text.override_text_color.map_or_else(
                || text.galley.job.sections.iter().any(|section| section.format.color.a() > 0),
                |color| color.a() > 0,
            ),
            _ => false,
        })
    };
    assert!(!visible_text("20%"), "the transparent bound readout became visible");
    assert!(visible_text("20 %"), "the visible value was not drawn");
    let visible_color = output.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.job.text == "20 %" => {
            text.galley.job.sections.first().map(|section| section.format.color)
        }
        _ => None,
    });
    assert_eq!(visible_color, Some(Color32::from_rgb(0xAA, 0xBB, 0xCC)), "palette token kept its theme color");
}

#[test]
fn a_control_id_color_still_colors_token_drawings() {
    let mut amount = parameter("amount", false);
    amount.value = 0.2;
    let canvas = Arc::new(DeviceUi {
        size: [80.0, 30.0],
        style: Some("#amount { color: #445566; }".into()),
        controls: vec![CustomControl {
            active_when: None,
            id: "amount".into(),
            name: "Amount".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 80.0, 30.0],
            widget: None,
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("amount")),
            drawing: vec![Draw::Text {
                position: [40.0.into(), 4.0.into()],
                text: String::new(),
                color: [3, 1, 1, 255],
                size: 9.0,
                parameter: Some("amount".into()),
                decimals: 0,
                align: TextAlign::Center,
                format: TextFormat::Percent,
            }],
        }],
        ..Default::default()
    });
    let parameters = [amount];
    let mut actions = Vec::new();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let _frame = crate::kit::native_css::frame(ui);
        show(
            ui,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(80.0, 30.0)),
            &canvas,
            &crate::detail::device_widgets::PanelState::none(),
            &parameters,
            TrackId(1),
            &crate::detail::detail_view::DeviceAt(vec![0]),
            &mut actions,
        );
    });
    output.textures_delta.clear();
    let color = output.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.job.text == "20%" => {
            text.galley.job.sections.first().map(|section| section.format.color)
        }
        _ => None,
    });
    assert_eq!(color, Some(Color32::from_rgb(0x44, 0x55, 0x66)));
}

/// A number typed into a dial shows on its value text under it (`0 st`): on the readout's line, as
/// wide as the dial, not over the dial, which stays in sight. A button is its own text, so the
/// whole button takes it.
#[test]
fn a_number_typed_into_a_dial_shows_on_its_readout_line() {
    let control = |widget: Widget| CustomControl {
        id: "pitch".into(),
        name: "Pitch".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 60.0, 80.0],
        widget: Some(widget),
        visible_when: None,
        active_when: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new("pitch")),
        drawing: Vec::new(),
    };
    let dial = control(Widget::Dial {
        label: "Pitch".into(),
        decimals: 0,
        format: Default::default(),
        image: None,
        readout: None,
    });
    let parameters = [parameter("pitch", false)];
    let values = Values::new(&parameters);
    let bounds = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(60.0, 80.0));
    let drawings = dial.drawings_with_palette(&widget_palette());
    let Some(line) = readout_line(&dial, &drawings, bounds, &values) else {
        panic!("a dial has a readout");
    };
    assert_eq!((line.left(), line.right()), (bounds.left(), bounds.right()), "as wide as the dial");
    // The SDK puts a dial's readout 16 units above its bottom, under the dial.
    assert!((line.top() - (bounds.bottom() - 16.0)).abs() < 0.01, "{line:?}");
    assert!(line.bottom() <= bounds.bottom(), "{line:?}");
    let button = control(Widget::Button { label: "On".into(), off_label: None, indicator: false });
    let drawings = button.drawings_with_palette(&widget_palette());
    assert_eq!(readout_line(&button, &drawings, bounds, &values), None, "a button is its own text");
}

/// A number typed into a control is read in the unit its value shows in: 50 on a percentage is
/// 50 %, 30 on a balance 30 to one side, 250 on seconds shown as milliseconds 250 ms (#1745: a
/// typed Scale of 50 set 200 %).
#[test]
fn a_typed_number_is_read_in_the_unit_its_value_shows_in() {
    use suhina_device_sdk::ui::TextFormat;
    assert_eq!(typed_in_shown_unit(50.0, TextFormat::Percent, 1.0), 0.5);
    assert_eq!(typed_in_shown_unit(-30.0, TextFormat::Balance, 0.0), -0.3);
    assert_eq!(typed_in_shown_unit(250.0, TextFormat::Seconds, 0.1), 0.25);
    assert_eq!(typed_in_shown_unit(2.0, TextFormat::Seconds, 1.5), 2.0, "shown in seconds, typed in seconds");
    assert_eq!(typed_in_shown_unit(-6.0, TextFormat::Decibels, 0.0), -6.0);
    assert_eq!(typed_in_shown_unit(440.0, TextFormat::Frequency, 1000.0), 440.0);
}

/// A percent readout drawn as a `Draw::Value` inverts its displayed expression for typed input
/// and keeps its readout line, though only `Draw::Text` carries a `TextFormat`.
#[test]
fn a_draw_value_percent_readout_keeps_its_unit_and_line() {
    use suhina_device_sdk::ui::{Draw, TextAlign, UiValue};
    let expression = UiValue::parameter("mix", false) * UiValue::from(100.0);
    let control = CustomControl {
        widget: None,
        visible_when: None,
        active_when: None,
        id: "mix".into(),
        name: "Dry/Wet".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 64.0, 24.0],
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new("mix")),
        drawing: vec![Draw::Value {
            align: TextAlign::Center,
            position: [UiValue::from(32.0), UiValue::from(6.0)],
            value: expression.clone(),
            prefix: String::new(),
            suffix: " %".into(),
            color: [255; 4],
            size: 10.0,
            decimals: 1,
        }],
    };
    let mut percent = parameter("mix", false);
    percent.unit = "%".into();
    let parameters = [percent];
    let values = Values::new(&parameters);
    let bounds = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(64.0, 24.0));
    let drawings = control.drawings_with_palette(&widget_palette());
    let shown = shown_format(&control, &drawings, &parameters);
    assert!(matches!(shown, ShownFormat::Readout { .. }));
    let raw = shown.typed(50.0, parameters[0].value, &values);
    assert!((raw - 0.5).abs() < 1e-9, "50 % should set 0.5: {raw}");
    let shown_again = readout_at(&expression, &parameters[0], raw, &values);
    assert!((shown_again - 50.0).abs() < 1e-6, "the display should read 50 %, not {shown_again}");
    let line = readout_line(&control, &drawings, bounds, &values).expect("a Draw::Value readout line");
    assert_eq!((line.left(), line.right()), (bounds.left(), bounds.right()));
    assert!((line.top() - (bounds.top() + 6.0)).abs() < 0.01, "{line:?}");
}

/// A value drawing's scaled expression decides its typed unit: seconds shown as milliseconds
/// multiply by 1000, while a raw millisecond or percentage expression keeps the raw number.
#[test]
fn a_draw_value_readout_inverts_its_expression_and_keeps_raw_units() {
    use suhina_device_sdk::ui::{Draw, TextAlign, UiValue};
    let control = |expression: UiValue, suffix: &str, id: &str| CustomControl {
        widget: None,
        visible_when: None,
        active_when: None,
        id: id.into(),
        name: id.into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 64.0, 24.0],
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new(id)),
        drawing: vec![Draw::Value {
            align: TextAlign::Center,
            position: [UiValue::from(32.0), UiValue::from(6.0)],
            value: expression,
            prefix: String::new(),
            suffix: suffix.into(),
            color: [255; 4],
            size: 10.0,
            decimals: 1,
        }],
    };
    let mut attack = parameter("attack", false);
    attack.unit = "s".into();
    let parameters = [attack];
    let expression = UiValue::parameter("attack", false) * UiValue::from(1000.0);
    let ms = control(expression.clone(), " ms", "attack");
    let drawings = ms.drawings_with_palette(&widget_palette());
    let values = Values::new(&parameters);
    let shown = shown_format(&ms, &drawings, &parameters);
    assert!(matches!(shown, ShownFormat::Readout { .. }));
    let raw = shown.typed(250.0, parameters[0].value, &values);
    assert!((raw - 0.25).abs() < 1e-9, "250 ms should set 0.25 s: {raw}");
    let shown_again = readout_at(&expression, &parameters[0], raw, &values);
    assert!((shown_again - 250.0).abs() < 1e-6, "the display should read 250 ms, not {shown_again}");

    let mut delay = parameter("delay", false);
    delay.min = 0.0;
    delay.max = 4000.0;
    delay.value = 1200.0;
    delay.unit = "ms".into();
    let parameters = [delay];
    let expression = UiValue::parameter("delay", false);
    let raw_ms = control(expression.clone(), " ms", "delay");
    let drawings = raw_ms.drawings_with_palette(&widget_palette());
    let values = Values::new(&parameters);
    let shown = shown_format(&raw_ms, &drawings, &parameters);
    let raw = shown.typed(250.0, parameters[0].value, &values);
    assert!((raw - 250.0).abs() < 1e-9, "a raw millisecond display stores 250: {raw}");
    assert!((readout_at(&expression, &parameters[0], raw, &values) - 250.0).abs() < 1e-6);

    let mut gain = parameter("gain", false);
    gain.min = -24.0;
    gain.max = 24.0;
    gain.value = 0.0;
    gain.unit = "dB".into();
    let db = control(UiValue::parameter("gain", false), " dB", "gain");
    let drawings = db.drawings_with_palette(&widget_palette());
    let parameters = [gain];
    let values = Values::new(&parameters);
    let shown = shown_format(&db, &drawings, &parameters);
    assert!((shown.typed(-6.0, parameters[0].value, &values) + 6.0).abs() < 1e-9);

    let mut amount = parameter("amount", false);
    amount.min = 0.0;
    amount.max = 100.0;
    amount.value = 40.0;
    amount.unit = "%".into();
    let parameters = [amount];
    let raw_percent = control(UiValue::parameter("amount", false), " %", "amount");
    let drawings = raw_percent.drawings_with_palette(&widget_palette());
    let values = Values::new(&parameters);
    let shown = shown_format(&raw_percent, &drawings, &parameters);
    let raw = shown.typed(50.0, parameters[0].value, &values);
    assert!((raw - 50.0).abs() < 1e-9, "a raw percentage display stores 50: {raw}");
}

/// A dial's computed readout is inverted so a typed number sets the value shown, and typed input
/// follows the primary binding even when the control has an X binding too.
#[test]
fn dial_readouts_and_two_axis_controls_pick_the_primary_unit() {
    use suhina_device_sdk::ui::TextFormat;
    let layout =
        suhina_device_registry::layout("fm-synth").and_then(|layout| layout.as_ref().ok()).expect("FM Synth layout");
    let canvas = layout.ui.as_ref().expect("compact canvas");
    let dial = canvas.controls.iter().find(|c| c.id == "op1.phase_wave").expect("Op Phase dial");
    let mut phase = parameter("op1.phase", false);
    phase.unit = "%".into();
    let parameters = [phase];
    let drawings = dial.drawings_with_palette(&widget_palette());
    let values = Values::new(&parameters);
    let shown = shown_format(dial, &drawings, &parameters);
    assert!(matches!(shown, ShownFormat::Readout { .. }), "Phase shows degrees, not raw 0..1");
    let half = shown.typed(180.0, parameters[0].value, &values);
    assert!((half - 0.5).abs() < 1e-9, "180 degrees should set phase 0.5: {half}");
    let quarter = shown.typed(90.0, parameters[0].value, &values);
    assert!((quarter - 0.25).abs() < 1e-9, "90 degrees should set phase 0.25: {quarter}");

    let rate = canvas.controls.iter().find(|c| c.id == "lfo2Rate_main_low").expect("LFO 2 Rate dial");
    let rate_parameters = [parameter("lfo2Rate", false)];
    let drawings = rate.drawings_with_palette(&widget_palette());
    let values = Values::new(&rate_parameters);
    let shown = shown_format(rate, &drawings, &rate_parameters);
    let one_hz = shown.typed(1.0, rate_parameters[0].value, &values);
    let expected = 3.912023005428146 / 7.313220387090301;
    assert!((one_hz - expected).abs() < 1e-6, "typing 1 Hz should set the mapped rate: {one_hz} vs {expected}");

    let expanded = layout.expanded.as_ref().expect("expanded canvas");
    let handle = expanded.controls.iter().find(|c| c.id == "filter_point_x").expect("filter handle");
    let mut frequency = parameter("filterFreq", true);
    frequency.unit = "Hz".into();
    let mut resonance = parameter("filterRes", false);
    resonance.unit = "%".into();
    let parameters = [frequency, resonance];
    let drawings = handle.drawings_with_palette(&widget_palette());
    let values = Values::new(&parameters);
    let shown = shown_format(handle, &drawings, &parameters);
    assert_eq!(shown, ShownFormat::Format(TextFormat::Percent), "typed input edits Y (resonance)");
    assert_eq!(shown.typed(50.0, 0.2, &values), 0.5);
}

/// A non-monotonic computed readout is not inverted by endpoint direction alone, and falls back
/// to its format; a value drawing falls back to its raw parameter value.
#[test]
fn a_non_monotonic_readout_is_not_inverted_as_monotonic() {
    use suhina_device_sdk::ui::{TextFormat, UiValue};
    let parameters = [parameter("phase", false)];
    let expression = (UiValue::parameter("phase", false) * UiValue::from((2.5 * std::f64::consts::PI) as f32)).sin();
    let values = Values::new(&parameters);
    assert_eq!(
        invert_readout(&expression, &parameters[0], 0.5, &values),
        None,
        "a folded sin readout has no monotonic inverse"
    );
    let dial = ShownFormat::Readout {
        expression: expression.clone(),
        parameter: "phase".into(),
        fallback: TextFormat::Percent,
    };
    assert_eq!(dial.typed(50.0, parameters[0].value, &values), 0.5, "the dial format applies on fallback");
    let value = ShownFormat::Readout { expression, parameter: "phase".into(), fallback: TextFormat::Number };
    assert_eq!(value.typed(0.7, parameters[0].value, &values), 0.7, "a value drawing falls back to the raw value");
}

/// Inversion evaluates computed readouts against the canvas's host values, not zero for `#time`.
#[test]
fn a_computed_readout_inverts_with_the_canvases_host_values() {
    use suhina_device_sdk::ui::UiValue;
    let mut phase = parameter("phase", false);
    phase.min = 0.0;
    phase.max = 100.0;
    phase.value = 25.0;
    let parameters = [phase];
    let expression = UiValue::parameter("phase", false) * UiValue::from(2.0)
        + UiValue::parameter(suhina_device_sdk::ui::TIME_ID, false) * UiValue::from(-1.0);
    let timed = Values { time: 10.0, ..Values::new(&parameters) };
    let raw = invert_readout(&expression, &parameters[0], 10.0, &timed).expect("p = 10 shows 10 at time 10");
    assert!((raw - 10.0).abs() < 1e-6, "typing the shown 10 sets 10: {raw}");
    let untimed = Values::new(&parameters);
    let raw = invert_readout(&expression, &parameters[0], 10.0, &untimed).expect("2p = 10 without time");
    assert!((raw - 5.0).abs() < 1e-6, "without the host time the same readout would set 5: {raw}");
}

/// A composite control's typed line follows its primary parameter, not an unrelated value
/// drawing that happens to come first; several tied value drawings (a meter's scale ticks) are
/// not a single readout and typed input sets the parameter directly.
#[test]
fn a_composite_controls_value_readouts_follow_its_primary_parameter() {
    use suhina_device_sdk::ui::{Draw, TextAlign, TextFormat, UiValue};
    let layout =
        suhina_device_registry::layout("multiband").and_then(|layout| layout.as_ref().ok()).expect("Multiband layout");
    let canvas = layout.ui.as_ref().expect("compact canvas");
    let meter = canvas.controls.iter().find(|c| c.id == "meter").expect("Output meter");
    let mut meter_range = parameter("meterRange", false);
    meter_range.min = 12.0;
    meter_range.max = 96.0;
    meter_range.value = 60.0;
    meter_range.unit = "dB".into();
    let parameters = [meter_range];
    let values = Values::new(&parameters);
    let bounds = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(meter.bounds[2], meter.bounds[3]));
    let drawings = meter.drawings_with_palette(&widget_palette());
    let line = readout_line(meter, &drawings, bounds, &values).expect("meter range readout line");
    assert!((line.top() - (bounds.top() + 136.0)).abs() < 0.01, "the range readout is at the meter's bottom: {line:?}");
    assert!((line.top() - (bounds.top() + 11.0)).abs() > 50.0, "the line must not sit on the Peak readout: {line:?}");
    let shown = shown_format(meter, &drawings, &parameters);
    assert_eq!(shown, ShownFormat::Format(TextFormat::Number), "the scale ticks are not a single readout");
    assert_eq!(shown.typed(60.0, parameters[0].value, &values), 60.0, "typing 60 dB keeps a 60 dB range");

    let control = CustomControl {
        widget: None,
        visible_when: None,
        active_when: None,
        id: "composite".into(),
        name: "Composite".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 64.0, 24.0],
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new("gain")),
        drawing: vec![
            Draw::Value {
                align: TextAlign::Center,
                position: [UiValue::from(32.0), UiValue::from(2.0)],
                value: UiValue::from(0.0),
                prefix: String::new(),
                suffix: " %".into(),
                color: [255; 4],
                size: 10.0,
                decimals: 0,
            },
            Draw::Value {
                align: TextAlign::Center,
                position: [UiValue::from(32.0), UiValue::from(14.0)],
                value: UiValue::parameter("gain", false),
                prefix: String::new(),
                suffix: " dB".into(),
                color: [255; 4],
                size: 10.0,
                decimals: 1,
            },
        ],
    };
    let mut gain = parameter("gain", false);
    gain.unit = "dB".into();
    let parameters = [gain];
    let values = Values::new(&parameters);
    let drawings = control.drawings_with_palette(&widget_palette());
    let bounds = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(64.0, 24.0));
    let line = readout_line(&control, &drawings, bounds, &values).expect("gain readout line");
    assert!((line.top() - (bounds.top() + 14.0)).abs() < 0.01, "the gain readout, not the unrelated percent: {line:?}");
    let shown = shown_format(&control, &drawings, &parameters);
    assert!(matches!(shown, ShownFormat::Readout { .. }));
    assert_eq!(shown.typed(0.75, parameters[0].value, &values), 0.75, "the gain identity readout keeps the raw value");
}

/// Typing a new range into the Multiband meter's canvas sets the range directly, rather than
/// inverting one of its scale ticks and clamping it to the tick range.
#[test]
fn typing_a_meter_range_on_the_canvas_sets_the_range() {
    use suhina_device_sdk::ui::DeviceUi;
    let layout =
        suhina_device_registry::layout("multiband").and_then(|layout| layout.as_ref().ok()).expect("Multiband layout");
    let compact = layout.ui.as_ref().expect("compact canvas");
    let meter = compact.controls.iter().find(|c| c.id == "meter").expect("Output meter");
    let mut control = meter.clone();
    control.bounds = [0.0, 0.0, 48.0, 148.0];
    let canvas = Arc::new(DeviceUi { size: [48.0, 148.0], controls: vec![control], ..Default::default() });
    let mut meter_range = parameter("meterRange", false);
    meter_range.min = 12.0;
    meter_range.max = 96.0;
    meter_range.value = 30.0;
    meter_range.unit = "dB".into();
    let mut events = click_to_focus(Pos2::new(24.0, 74.0));
    events.push(vec![egui::Event::Text("60".into())]);
    events.push(key(egui::Key::Enter));
    let actions = frames(&canvas, Vec2::new(48.0, 148.0), &[meter_range], events);
    let typed = actions
        .iter()
        .filter(|a| a.params["param"] == "meterRange")
        .filter_map(|a| a.params["value"].as_f64())
        .next_back();
    assert_eq!(typed, Some(60.0), "typing 60 sets a 60 dB range: {actions:?}");
}

/// Typing a percentage into a Lion matrix cell stores the bipolar fraction shown.
#[test]
fn typing_a_matrix_cell_percent_sets_the_bipolar_amount() {
    use suhina_device_sdk::ui::DeviceUi;
    let layout = suhina_device_registry::layout("lion").and_then(|layout| layout.as_ref().ok()).expect("Lion layout");
    let expanded = layout.expanded.as_ref().expect("expanded canvas");
    let cell = expanded
        .controls
        .iter()
        .find(|c| c.y.as_ref().is_some_and(|b| b.parameter == "modInputLfo1"))
        .expect("matrix cell");
    let mut control = cell.clone();
    control.bounds = [0.0, 0.0, 59.0, 13.0];
    control.visible_when = None;
    let canvas = Arc::new(DeviceUi { size: [59.0, 13.0], controls: vec![control], ..Default::default() });
    let mut amount = parameter("modInputLfo1", false);
    amount.min = -1.0;
    amount.max = 1.0;
    amount.value = 0.0;
    amount.unit = "%".into();
    let mut events = click_to_focus(Pos2::new(29.5, 6.5));
    events.push(vec![egui::Event::Text("50".into())]);
    events.push(key(egui::Key::Enter));
    let actions = frames(&canvas, Vec2::new(59.0, 13.0), &[amount], events);
    let typed = actions
        .iter()
        .filter(|a| a.params["param"] == "modInputLfo1")
        .filter_map(|a| a.params["value"].as_f64())
        .next_back();
    assert_eq!(typed, Some(0.5), "typing 50 sets half: {actions:?}");
}

/// A two-axis control's typed line and shown format follow its primary (Y) axis, not an X-axis
/// text drawing that comes first.
#[test]
fn a_two_axis_controls_typed_line_follows_its_primary_axis() {
    use suhina_device_sdk::ui::{Draw, TextAlign, TextFormat, UiValue};
    let text = |parameter: &str, format: TextFormat, y: f32| Draw::Text {
        position: [UiValue::from(32.0), UiValue::from(y)],
        text: String::new(),
        color: [255; 4],
        size: 10.0,
        parameter: Some(parameter.into()),
        decimals: 0,
        align: TextAlign::Center,
        format,
    };
    let control = CustomControl {
        widget: None,
        visible_when: None,
        active_when: None,
        id: "two-axis".into(),
        name: "Two axis".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 64.0, 32.0],
        gesture: UiGesture::Drag,
        x: Some(UiBinding::new("cutoff")),
        y: Some(UiBinding::new("gain")),
        drawing: vec![text("cutoff", TextFormat::Frequency, 2.0), text("gain", TextFormat::Decibels, 18.0)],
    };
    let mut cutoff = parameter("cutoff", false);
    cutoff.unit = "Hz".into();
    let mut gain = parameter("gain", false);
    gain.unit = "dB".into();
    let parameters = [cutoff, gain];
    let values = Values::new(&parameters);
    let bounds = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(64.0, 32.0));
    let drawings = control.drawings_with_palette(&widget_palette());
    let line = readout_line(&control, &drawings, bounds, &values).expect("Y axis readout line");
    assert!((line.top() - (bounds.top() + 18.0)).abs() < 0.01, "the gain readout, not cutoff: {line:?}");
    assert_eq!(shown_format(&control, &drawings, &parameters), ShownFormat::Format(TextFormat::Decibels));
    let x_only = CustomControl { drawing: vec![text("cutoff", TextFormat::Frequency, 2.0)], ..control };
    let drawings = x_only.drawings_with_palette(&widget_palette());
    let line = readout_line(&x_only, &drawings, bounds, &values).expect("X axis text fallback");
    assert!((line.top() - (bounds.top() + 2.0)).abs() < 0.01, "the only bound text is on the X axis: {line:?}");
}

/// The Bus Compressor's compact Dry/Wet readout carries its percentage format, so typing 50 sets
/// 50 % rather than clamping to 100 % as a raw value.
#[test]
fn bus_compressor_dry_wet_takes_a_typed_percentage() {
    let panel = suhina_device_registry::panel("bus-compressor").expect("bus compressor panel");
    let parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let values = Values::new(&parameters);
    let canvas = panel.ui.as_ref().expect("the compact panel");
    let control = canvas.controls.iter().find(|c| c.id == "mix").expect("Dry/Wet control");
    let parameter = parameters.iter().find(|p| p.id == "mix").expect("Dry/Wet parameter");
    let drawings = control.drawings_with_palette(&widget_palette());
    let shown = shown_format(control, &drawings, &parameters);
    assert_eq!(shown, ShownFormat::Format(suhina_device_sdk::ui::TextFormat::Percent));
    assert_eq!(shown.typed(50.0, parameter.value, &values), 0.5);
}

/// The EQ's canvas follows its room: given a taller place it grows to it (its display with it),
/// and a shorter one keeps its own height and scrolls (#1745).
#[test]
fn the_eqs_canvas_grows_with_its_room() {
    let canvas = suhina_device_eq::panel::layout().ui.expect("the compact panel");
    assert!(follows_room(&canvas));
    assert_eq!(fitted_size(&canvas, 300.0), Vec2::new(canvas.size[0], 300.0));
    assert_eq!(fitted_size(&canvas, 120.0).y, canvas.size[1], "shorter: its own height");
    let curve = canvas.controls.iter().find(|c| matches!(c.widget, Some(Widget::EqCurve))).map(|c| c.bounds);
    let grown = canvas
        .controls
        .iter()
        .find(|c| matches!(c.widget, Some(Widget::EqCurve)))
        .map(|c| fitted_control_bounds(c, canvas.size[1] - 300.0));
    assert_eq!(grown.map(|b| b[3]), curve.map(|b| b[3] + 300.0 - canvas.size[1]), "the display grows");
    let scale =
        canvas.controls.iter().find(|c| c.id == "scale").map(|c| fitted_control_bounds(c, canvas.size[1] - 300.0));
    assert_eq!(scale, canvas.controls.iter().find(|c| c.id == "scale").map(|c| c.bounds), "Scale stays");
    // The strip is scaled to its rect instead; growing it too would scale the growth again.
    let strip = suhina_device_eq::panel::layout().expanded.expect("the strip");
    assert!(!follows_room(&strip));
    assert_eq!(fitted_size(&strip, 600.0), Vec2::from(strip.size));
}

/// How low a strip's header drags it depends on what its canvas holds, not on its device (#1772).
#[test]
fn a_strip_with_a_display_has_a_readable_least_height() {
    use crate::detail::detail_view::{STRIP_LEAST, STRIP_LOWEST, strip_least};
    let strip = |device: &str| {
        suhina_device_registry::layout(device)
            .and_then(|l| l.as_ref().ok()?.expanded.clone())
            .expect("an expanded strip")
    };
    assert_eq!(strip_least(&strip("eq")), STRIP_LEAST);
    let mut multiband = strip("multiband");
    let least = strip_least(&multiband);
    assert!(least >= multiband.size[1] && least < STRIP_LEAST, "{least}");
    multiband.controls.retain(|c| !matches!(c.widget, Some(Widget::Handle { .. })));
    assert_eq!(strip_least(&multiband), STRIP_LOWEST, "nothing on it is dragged");
}

#[test]
fn cycling_scope_pointer_mapping_sets_tilt_and_hold() {
    let tilt = GraphParameter::new(&suhina_device_sdk::Parameter::new("tilt", "Tilt", (0., 1.), 0.5), 0.5);
    let hold = GraphParameter::new(&suhina_device_sdk::Parameter::new("hold", "Hold", (0., 1.), 0.), 0.);
    let bounds = Rect::from_min_size(Pos2::new(10., 20.), Vec2::new(140., 58.));
    assert_eq!(cycling_values(&tilt, &hold, bounds, Pos2::new(10., 78.)), (0., 0.));
    assert_eq!(cycling_values(&tilt, &hold, bounds, Pos2::new(150., 20.)), (1., 1.));
    assert_eq!(cycling_values(&tilt, &hold, bounds, Pos2::new(80., 49.)), (0.5, 0.5));
    // Pointer positions outside the bounds clamp to the edges.
    assert_eq!(cycling_values(&tilt, &hold, bounds, Pos2::new(-50., 200.)), (0., 0.));
    assert_eq!(cycling_values(&tilt, &hold, bounds, Pos2::new(500., -50.)), (1., 1.));
}

#[test]
fn a_cycling_scope_with_a_128_byte_id_keeps_command_gestures_bounded() {
    let tilt = GraphParameter::new(&suhina_device_sdk::Parameter::new("env2_tilt", "Tilt", (0., 1.), 0.5), 0.5);
    let hold = GraphParameter::new(&suhina_device_sdk::Parameter::new("env2_hold", "Hold", (0., 1.), 0.), 0.);
    let canvas = Arc::new(DeviceUi {
        size: [160., 80.],
        controls: vec![CustomControl {
            id: "c".repeat(128),
            name: "Cycling Envelope shape".into(),
            tooltip: String::new(),
            bounds: [0., 0., 160., 80.],
            widget: Some(Widget::CyclingScope { tilt: "env2_tilt".into(), hold: "env2_hold".into() }),
            visible_when: None,
            active_when: None,
            gesture: UiGesture::Position,
            x: None,
            y: None,
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let parameters = [tilt, hold];
    let center = Pos2::new(80., 40.);
    let drag = pointer_gesture(&canvas, &parameters, center, Some(Pos2::new(130., 15.)));
    let edits: Vec<&Action> = drag.iter().filter(|action| action.id == "device.setParam").collect();
    assert!(!edits.is_empty(), "a drag of the cycling scope sent no edits: {drag:?}");
    let gesture = edits[0].params["gesture"].as_str().expect("a gesture string");
    assert!(!gesture.is_empty() && gesture.len() <= 128, "gesture length {}", gesture.len());
    assert!(edits.iter().all(|action| action.params["gesture"] == gesture), "both axes share one gesture: {edits:?}");
    assert!(edits.iter().any(|action| action.params["param"] == "env2_tilt"), "{edits:?}");
    assert!(edits.iter().any(|action| action.params["param"] == "env2_hold"), "{edits:?}");
    let reset = pointer_gesture_with_clicks(&canvas, &parameters, center, None, 2);
    let resets: Vec<&Action> = reset.iter().filter(|action| action.id == "device.setParam").collect();
    assert!(resets.iter().any(|action| action.params["param"] == "env2_tilt"), "double-click did not reset: {reset:?}");
    assert!(resets.iter().any(|action| action.params["param"] == "env2_hold"), "double-click did not reset: {reset:?}");
    for action in resets {
        let gesture = action.params["gesture"].as_str().expect("a gesture string");
        assert!(!gesture.is_empty() && gesture.len() <= 128, "reset gesture length {}", gesture.len());
    }
}

#[test]
fn oscillator_scope_maps_wave_labels_and_handles_both_oscillator_lists() {
    use suhina_dsp::oscillator::Waveform;
    let parameter = |options: &[&str], value: f64| {
        let mut p = suhina_device_sdk::Parameter::new("wave", "Wave", (0., (options.len() - 1) as f64), 0.);
        p.control = suhina_device_sdk::ParameterControl::Choice;
        p.ui.options = options.iter().map(|s| (*s).to_string()).collect();
        GraphParameter::new(&p, value)
    };
    let osc1 = ["Sine", "Triangle", "Shark Tooth", "Saturated", "Saw", "Pulse", "Rectangle"];
    for (index, expected) in [
        Waveform::Sine,
        Waveform::Triangle,
        Waveform::SharkTooth,
        Waveform::Saturated,
        Waveform::Saw,
        Waveform::Pulse,
        Waveform::Rectangle,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(oscillator_waveform(&parameter(&osc1, index as f64)), expected);
    }
    let osc2 = ["Sine", "Triangle", "Saturated", "Saw", "Rectangle"];
    for (index, expected) in
        [Waveform::Sine, Waveform::Triangle, Waveform::Saturated, Waveform::Saw, Waveform::Rectangle]
            .into_iter()
            .enumerate()
    {
        assert_eq!(oscillator_waveform(&parameter(&osc2, index as f64)), expected);
    }
}

#[test]
fn oscillator_preview_draws_clean_edges_without_midpoint_spikes() {
    use suhina_dsp::oscillator::Waveform;
    let saw = oscillator_preview(Waveform::Saw, 0.0, 160);
    // At phase zero and at the half-way cycle wrap, an ideal saw is at its trough, not at the
    // midpoint PolyBLEP puts its edge sample on.
    assert!((saw[0] + 1.0).abs() < 1e-9, "start: {}", saw[0]);
    assert!((saw[80] + 1.0).abs() < 1e-9, "wrap: {}", saw[80]);
    assert!(saw[1..80].iter().any(|&v| v > 0.9));
    let shaped = oscillator_preview(Waveform::Saw, 0.35, 160);
    assert!((shaped[0] + 1.0).abs() < 1e-9);
    assert!((shaped[80] + 1.0).abs() < 1e-9);
    let pulse = oscillator_preview(Waveform::Pulse, 0.35, 160);
    assert!(pulse.iter().all(|v| (v.abs() - 1.0).abs() < 1e-9), "{pulse:?}");
    let rectangle = oscillator_preview(Waveform::Rectangle, 0.35, 160);
    assert!(rectangle.iter().all(|v| (v.abs() - 1.0).abs() < 1e-9));
    for waveform in [Waveform::Sine, Waveform::Triangle, Waveform::SharkTooth, Waveform::Saturated] {
        let values = oscillator_preview(waveform, 0.35, 160);
        assert!(values.iter().all(|v| v.is_finite() && v.abs() <= 1.5), "{waveform:?}");
    }
}

#[test]
fn oscillator_mix_preview_sums_sources_respects_switches_and_noise() {
    let choice = |id: &str, options: &[&str], value: f64| {
        let mut parameter = suhina_device_sdk::Parameter::new(id, id, (0., (options.len() - 1) as f64), value);
        parameter.control = suhina_device_sdk::ParameterControl::Choice;
        parameter.ui.options = options.iter().map(|s| (*s).to_string()).collect();
        parameter
    };
    let continuous =
        |id: &str, min: f64, max: f64, value: f64| suhina_device_sdk::Parameter::new(id, id, (min, max), value);
    let params = [
        choice("osc1_wave", &["Sine", "Saw"], 0.),
        continuous("osc1_shape", 0., 1., 0.),
        continuous("osc1_gain", -70.6, 6., -6.0206),
        continuous("osc1_on", 0., 1., 1.),
        continuous("osc1_oct", -2., 3., 0.),
        choice("osc2_wave", &["Sine", "Triangle", "Saw"], 0.),
        continuous("osc2_gain", -70.6, 6., -6.0206),
        continuous("osc2_on", 0., 1., 1.),
        continuous("osc2_oct", -2., 3., 0.),
        continuous("osc2_detune", -7., 7., 0.),
        continuous("noise_gain", -70.6, 6., -18.),
        continuous("noise_on", 0., 1., 0.),
    ];
    let parameters: Vec<_> = params.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let sources = vec![
        OscillatorMixSource {
            wave: "osc1_wave".into(),
            shape: Some("osc1_shape".into()),
            gain: "osc1_gain".into(),
            enabled: Some("osc1_on".into()),
            octave: Some("osc1_oct".into()),
            detune: None,
        },
        OscillatorMixSource {
            wave: "osc2_wave".into(),
            shape: None,
            gain: "osc2_gain".into(),
            enabled: Some("osc2_on".into()),
            octave: Some("osc2_oct".into()),
            detune: Some("osc2_detune".into()),
        },
    ];
    let noise = NoiseMixSource { gain: "noise_gain".into(), enabled: Some("noise_on".into()) };
    // Two equal in-phase half-amplitude sines sum to full amplitude; a quarter cycle is the peak.
    let both = oscillator_mix_preview(&sources, Some(&noise), &parameters, 8);
    assert!((both[1] - 1.0).abs() < 0.01, "{both:?}");
    assert!(both.iter().all(|v| v.abs() <= 1.0));
    // Muting Osc 2 halves the sum.
    let mut muted = parameters.clone();
    muted.iter_mut().find(|p| p.id == "osc2_on").unwrap().value = 0.;
    let one = oscillator_mix_preview(&sources, Some(&noise), &muted, 8);
    assert!((one[1] - 0.5).abs() < 0.01, "{one:?}");
    // An octave up on Osc 2 moves its phase twice as fast, so the sum changes.
    let mut octave = parameters.clone();
    octave.iter_mut().find(|p| p.id == "osc2_oct").unwrap().value = 1.;
    let shifted = oscillator_mix_preview(&sources, Some(&noise), &octave, 8);
    assert!((shifted[1] - 0.5).abs() < 0.01, "at t=1/8 Osc 1 peaks and Osc 2 is silent: {shifted:?}");
    // All sources silent (muted) draw a flat line.
    let mut silent = parameters.clone();
    for id in ["osc1_on", "osc2_on"] {
        silent.iter_mut().find(|p| p.id == id).unwrap().value = 0.;
    }
    let flat = oscillator_mix_preview(&sources, Some(&noise), &silent, 8);
    assert!(flat.iter().all(|v| *v == 0.), "{flat:?}");
    // Noise adds deterministic movement only while it is on.
    let mut noisy = silent.clone();
    noisy.iter_mut().find(|p| p.id == "noise_on").unwrap().value = 1.;
    let first = oscillator_mix_preview(&sources, Some(&noise), &noisy, 8);
    let second = oscillator_mix_preview(&sources, Some(&noise), &noisy, 8);
    assert_eq!(first, second);
    assert!(first.iter().any(|v| v.abs() > 0.01), "{first:?}");
    // High gains clamp to the scope's unit range.
    let mut hot = parameters.clone();
    hot.iter_mut().find(|p| p.id == "osc1_gain").unwrap().value = 6.;
    hot.iter_mut().find(|p| p.id == "osc2_gain").unwrap().value = 6.;
    let clipped = oscillator_mix_preview(&sources, Some(&noise), &hot, 8);
    assert!(clipped.iter().all(|v| v.abs() <= 1.0));
    assert!(clipped.iter().any(|v| (v.abs() - 1.0).abs() < 1e-9));
}

/// The filter response curve leaves the plot through its bottom edge where the response falls
/// below the plotted range, instead of clamping to a flat line along the bottom.
#[test]
fn filter_response_curve_exits_the_plot_at_the_bottom() {
    use suhina_dsp::synth_filter::FilterKind;
    let field = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(120.0, 40.0));
    let points = filter_scope_points(FilterKind::LowPass, 200.0, 0.1, field, 128);
    assert!(points.len() == 129);
    assert!(points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    assert!(points[0].y >= field.top() && points[0].y <= field.bottom());
    let tail = &points[points.len() - 12..];
    assert!(tail.iter().all(|p| p.y > field.bottom() + 1.0), "the low-pass tail goes below the plot: {tail:?}");
    assert!(
        tail.windows(2).all(|pair| pair[1].y > pair[0].y),
        "and keeps falling rather than flattening on the bottom: {tail:?}"
    );
    let high_pass = filter_scope_points(FilterKind::HighPass, 20_000.0, 0.1, field, 128);
    let head = &high_pass[..12];
    assert!(head.iter().all(|p| p.y > field.bottom() + 1.0), "the high-pass head exits below: {head:?}");
    // At 100% resonance the zero-damping peak at cutoff clips above the top rather than falling
    // to the bottom of the graph as a false null.
    let resonant = filter_scope_points(FilterKind::LowPass, 20.0, 1.0, field, 128);
    assert!(resonant[0].y < field.top() - 1.0, "the resonant cutoff peak must clip above: {:?}", resonant[0]);
    let resonant_high = filter_scope_points(FilterKind::HighPass, 20_000.0, 1.0, field, 128);
    assert!(
        resonant_high[128].y < field.top() - 1.0,
        "the high-pass resonant cutoff peak must clip above: {:?}",
        resonant_high[128]
    );
}

/// An X/Y control with only its Y mapped to a macro (`macro_map`): its menu names each axis, so Y
/// can be unmapped and X mapped on its own, and a drag sends X alone.
#[test]
fn an_xy_control_s_menu_maps_and_unmaps_each_axis() {
    use crate::detail::macro_map::{MacroTargets, Mapped, publish};
    use egui_kittest::kittest::Queryable;
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 60.0],
        controls: vec![CustomControl {
            active_when: None,
            widget: None,
            visible_when: None,
            id: "xy".into(),
            name: "XY".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 40.0, 40.0],
            gesture: UiGesture::Drag,
            x: Some(UiBinding::new("a")),
            y: Some(UiBinding::new("b")),
            drawing: vec![],
        }],
        ..Default::default()
    });
    let parameters = vec![
        GraphParameter { name: "Cutoff".into(), ..parameter("a", false) },
        GraphParameter { name: "Resonance".into(), ..parameter("b", false) },
    ];
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let targets = MacroTargets {
        group: Some((serde_json::json!(0), "0/0".into(), (1..=8).map(|n| format!("Macro {n}")).collect())),
        mapped: vec![Mapped {
            param: "b".into(),
            group: serde_json::json!(0),
            target: "0/0".into(),
            number: 3,
            name: "Macro 3".into(),
        }],
    };
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300., 300.)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                publish(ui.ctx(), TrackId(1), &at, &targets);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(60., 60.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &at,
                    actions,
                );
            },
            Vec::new(),
        );
    harness.run_steps(2);
    // A drag moves X; Y follows its macro and sends nothing.
    let centre = harness.get_by_label("XY").rect().center();
    harness.drag_at(centre);
    harness.run();
    harness.hover_at(centre + Vec2::new(10.0, -10.0));
    harness.run();
    harness.drop_at(centre + Vec2::new(10.0, -10.0));
    harness.run();
    let set: Vec<&str> = harness
        .state()
        .iter()
        .filter(|a| a.id == "device.setParam")
        .filter_map(|a| a.params["param"].as_str())
        .collect();
    assert!(!set.is_empty() && set.iter().all(|p| *p == "a"), "{set:?}");
    harness.state_mut().clear();
    // The menu has an entry for each axis.
    harness.get_by_label("XY").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Map Cutoff to macro").is_some());
    harness.get_by_label("Unmap Resonance from Macro 3").click();
    harness.run();
    let unmap: Vec<_> = harness.state().iter().filter(|a| a.id == "macro.unmap").collect();
    assert_eq!(unmap.len(), 1);
    assert_eq!(unmap[0].params["param"], "b");
    assert_eq!(unmap[0].params["macro"], 3);
}

/// An X/Y control with both axes mapped to LFOs shows both mappings and offers both unmaps.
#[test]
fn an_xy_control_with_both_axes_mapped_offers_both_unmaps() {
    use egui_kittest::kittest::Queryable;
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 60.0],
        controls: vec![CustomControl {
            active_when: None,
            widget: None,
            visible_when: None,
            id: "xy".into(),
            name: "XY".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 40.0, 40.0],
            gesture: UiGesture::Drag,
            x: Some(UiBinding::new("a")),
            y: Some(UiBinding::new("b")),
            drawing: vec![],
        }],
        ..Default::default()
    });
    let parameters = vec![
        GraphParameter { name: "Cutoff".into(), ..parameter("a", false) },
        GraphParameter { name: "Resonance".into(), ..parameter("b", false) },
    ];
    let modulated = [
        crate::detail::detail_view::ModulatedParamBox {
            param: "a".into(),
            monitor_index: None,
            source: crate::detail::detail_view::DeviceAt::at(0),
            source_name: "LFO".into(),
            slot: 1,
            bipolar: true,
            min_bound: 0.0,
            max_bound: 1.0,
            effective: Some(0.25),
            clamped: 0,
        },
        crate::detail::detail_view::ModulatedParamBox {
            param: "b".into(),
            monitor_index: None,
            source: crate::detail::detail_view::DeviceAt::at(0),
            source_name: "LFO".into(),
            slot: 2,
            bipolar: true,
            min_bound: 0.0,
            max_bound: 1.0,
            effective: Some(0.75),
            clamped: 0,
        },
    ];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Utility".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("utility"),
        expanded: false,
    };
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300., 220.)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(60.0, 60.0)),
                    &canvas,
                    &state,
                    &parameters,
                    TrackId(1),
                    &at,
                    actions,
                );
            },
            Vec::new(),
        );
    harness.run_steps(2);
    harness.get_by_label("Cutoff and Resonance mapped by LFO").click();
    harness.run();
    assert!(harness.query_by_label("Unmap Cutoff from LFO slot 1").is_some());
    assert!(harness.query_by_label("Unmap Resonance from LFO slot 2").is_some());
}

/// The cycling envelope's scope (the Subtractive's `env2_tilt`/`env2_hold`) with only its hold
/// mapped to a macro (`macro_map`): a drag and a double-click send the tilt alone, and its menu
/// maps the tilt and unmaps the hold.
#[test]
fn a_cycling_scope_with_one_axis_mapped_sends_the_other_and_unmaps() {
    use crate::detail::macro_map::{MacroTargets, Mapped, publish};
    use egui_kittest::kittest::Queryable;
    let canvas = Arc::new(DeviceUi {
        size: [160., 80.],
        controls: vec![CustomControl {
            active_when: None,
            id: "cycling".into(),
            name: "Cycling Envelope shape".into(),
            tooltip: String::new(),
            bounds: [0., 0., 160., 80.],
            widget: Some(Widget::CyclingScope { tilt: "env2_tilt".into(), hold: "env2_hold".into() }),
            visible_when: None,
            gesture: UiGesture::Position,
            x: None,
            y: None,
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let parameters = vec![
        GraphParameter::new(&suhina_device_sdk::Parameter::new("env2_tilt", "Tilt", (0., 1.), 0.5), 0.5),
        GraphParameter::new(&suhina_device_sdk::Parameter::new("env2_hold", "Hold", (0., 1.), 0.), 0.),
    ];
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let targets = MacroTargets {
        group: Some((serde_json::json!(0), "0/0".into(), (1..=8).map(|n| format!("Macro {n}")).collect())),
        mapped: vec![Mapped {
            param: "env2_hold".into(),
            group: serde_json::json!(0),
            target: "0/0".into(),
            number: 2,
            name: "Macro 2".into(),
        }],
    };
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300., 300.)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                publish(ui.ctx(), TrackId(1), &at, &targets);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(160., 80.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &at,
                    actions,
                );
            },
            Vec::new(),
        );
    harness.run_steps(2);
    let centre = harness.get_by_label("Cycling Envelope shape").rect().center();
    harness.drag_at(centre);
    harness.run();
    harness.hover_at(centre + Vec2::new(30.0, -20.0));
    harness.run();
    harness.drop_at(centre + Vec2::new(30.0, -20.0));
    harness.run();
    let set: Vec<&str> = harness
        .state()
        .iter()
        .filter(|a| a.id == "device.setParam")
        .filter_map(|a| a.params["param"].as_str())
        .collect();
    assert!(!set.is_empty() && set.iter().all(|p| *p == "env2_tilt"), "the drag sends the tilt alone: {set:?}");
    harness.state_mut().clear();
    harness.get_by_label("Cycling Envelope shape").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Map Tilt to macro").is_some());
    harness.get_by_label("Unmap Hold from Macro 2").click();
    harness.run();
    let unmap: Vec<_> = harness.state().iter().filter(|a| a.id == "macro.unmap").collect();
    assert_eq!(unmap.len(), 1);
    assert_eq!(unmap[0].params["param"], "env2_hold");
    assert_eq!(unmap[0].params["macro"], 2);
}

/// The EQ's curve with a band's frequency mapped to a macro (`macro_map`): dragging the band moves
/// its gain alone, so the edit is not refused whole at the mapped frequency.
#[test]
fn a_band_with_its_frequency_mapped_drags_its_gain_alone() {
    use crate::detail::macro_map::{MacroTargets, Mapped, publish};
    use egui_kittest::kittest::Queryable;
    let canvas = Arc::new(suhina_device_eq::panel::layout().ui.expect("the compact panel"));
    let parameters: Vec<GraphParameter> = suhina_device_sdk::builtin::parameters(&suhina_device_eq::INFO)
        .iter()
        .map(|p| GraphParameter::new(p, p.default))
        .collect();
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let targets = MacroTargets {
        group: Some((serde_json::json!(0), "0/0".into(), (1..=8).map(|n| format!("Macro {n}")).collect())),
        mapped: vec![Mapped {
            param: "a1Frequency".into(),
            group: serde_json::json!(0),
            target: "0/0".into(),
            number: 1,
            name: "Macro 1".into(),
        }],
    };
    let size = Vec2::new(canvas.size[0], canvas.size[1]);
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(size + Vec2::splat(20.0)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                publish(ui.ctx(), TrackId(1), &at, &targets);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, size),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &at,
                    actions,
                );
            },
            Vec::new(),
        );
    harness.run_steps(3);
    let band = harness.get_by_label_contains("Band 1: ").rect().center();
    harness.drag_at(band);
    harness.run();
    for step in 1..=4 {
        harness.hover_at(band + Vec2::new(5.0, -5.0) * step as f32);
        harness.run();
    }
    harness.drop_at(band + Vec2::new(20.0, -20.0));
    harness.run();
    let named = |a: &Action| -> Vec<String> {
        match a.id {
            "device.setParam" => vec![a.params["param"].as_str().unwrap_or_default().to_owned()],
            "device.setParams" => a.params["ids"]
                .as_array()
                .map(|ids| ids.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    };
    let sent: Vec<String> = harness.state().iter().flat_map(named).collect();
    assert!(sent.iter().any(|p| p == "a1Gain"), "the gain follows the drag: {sent:?}");
    assert!(!sent.iter().any(|p| p == "a1Frequency"), "the mapped frequency is left out: {sent:?}");
}

/// A bordered rate field (the sampler's LFO rate) is drawn by a branch of its own: mapped to a
/// macro (`macro_map`), its drag sends nothing and its right-click unmaps it.
#[test]
fn a_mapped_rate_field_sends_nothing_and_unmaps() {
    use crate::detail::macro_map::{MacroTargets, Mapped, publish};
    use egui_kittest::kittest::Queryable;
    let canvas = Arc::new(DeviceUi {
        size: [80.0, 40.0],
        controls: vec![CustomControl {
            active_when: None,
            widget: Some(Widget::Number {
                decimals: 2,
                format: suhina_device_sdk::ui::TextFormat::Frequency,
                color: [255, 255, 255, 255],
                center: true,
                bordered: true,
                prefix: String::new(),
                suffix: String::new(),
            }),
            visible_when: None,
            id: "rate".into(),
            name: "Rate".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 60.0, 20.0],
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("a")),
            drawing: vec![],
        }],
        ..Default::default()
    });
    let parameters = vec![GraphParameter { name: "LFO rate".into(), ..parameter("a", false) }];
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let targets = MacroTargets {
        group: Some((serde_json::json!(0), "0/0".into(), (1..=8).map(|n| format!("Macro {n}")).collect())),
        mapped: vec![Mapped {
            param: "a".into(),
            group: serde_json::json!(0),
            target: "0/0".into(),
            number: 2,
            name: "Macro 2".into(),
        }],
    };
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300., 300.)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                publish(ui.ctx(), TrackId(1), &at, &targets);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(80., 40.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &at,
                    actions,
                );
            },
            Vec::new(),
        );
    harness.run_steps(2);
    let centre = harness.get_by_label("Rate").rect().center();
    harness.drag_at(centre);
    harness.run();
    harness.hover_at(centre + Vec2::new(30.0, 0.0));
    harness.run();
    harness.drop_at(centre + Vec2::new(30.0, 0.0));
    harness.run();
    assert!(harness.state().iter().all(|a| a.id != "device.setParam"), "{:?}", harness.state());
    harness.get_by_label("Rate").click_secondary();
    harness.run();
    harness.get_by_label("Unmap from Macro 2").click();
    harness.run();
    let unmap: Vec<_> = harness.state().iter().filter(|a| a.id == "macro.unmap").collect();
    assert_eq!(unmap.len(), 1);
    assert_eq!(unmap[0].params["param"], "a");
}

/// An envelope on a device inside a nested group with its decay mapped to a macro (`macro_map`):
/// a point's drag sends its free parameter to the device's whole path and leaves the mapped one
/// to the macro, and a right-click on the point maps and unmaps each of its parameters.
#[test]
fn a_nested_envelope_follows_its_macros_and_maps_from_its_points() {
    use crate::detail::macro_map::{MacroTargets, Mapped, publish};
    use egui_kittest::kittest::Queryable;
    let canvas = Arc::new(DeviceUi {
        size: [200.0, 60.0],
        controls: vec![CustomControl {
            active_when: None,
            widget: Some(Widget::Envelope {
                attack: "a".into(),
                decay: "d".into(),
                level: "s".into(),
                release: Some("r".into()),
            }),
            visible_when: None,
            id: "env".into(),
            name: "Envelope".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 200.0, 60.0],
            gesture: UiGesture::Drag,
            x: None,
            y: None,
            drawing: vec![],
        }],
        ..Default::default()
    });
    let named = |id: &str, name: &str| GraphParameter { name: name.into(), value: 0.2, ..parameter(id, false) };
    let parameters = vec![named("a", "Attack"), named("d", "Decay"), named("s", "Sustain"), named("r", "Release")];
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 1, 0, 0]);
    let targets = MacroTargets {
        group: Some((serde_json::json!("0/0/1"), "0/0".into(), (1..=8).map(|n| format!("Macro {n}")).collect())),
        mapped: vec![Mapped {
            param: "d".into(),
            group: serde_json::json!("0/0/1"),
            target: "0/0".into(),
            number: 2,
            name: "Macro 2".into(),
        }],
    };
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300., 300.)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                publish(ui.ctx(), TrackId(1), &at, &targets);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(200., 60.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &at,
                    actions,
                );
            },
            Vec::new(),
        );
    harness.run_steps(2);
    let centre = harness.get_by_label("Decay + Sustain").rect().center();
    harness.hover_at(centre);
    harness.run();
    harness.drag_at(centre);
    harness.run();
    harness.hover_at(centre + Vec2::new(20.0, 10.0));
    harness.run();
    harness.drop_at(centre + Vec2::new(20.0, 10.0));
    harness.run();
    let sent: Vec<_> = harness.state().iter().filter(|a| a.id == "device.setParam").collect();
    assert!(sent.iter().any(|a| a.params["param"] == "s"), "the free sustain moves: {sent:?}");
    assert!(sent.iter().all(|a| a.params["param"] != "d"), "the mapped decay is left out: {sent:?}");
    assert!(sent.iter().all(|a| a.params["device"] == at.value()), "the device's whole path: {sent:?}");
    harness.hover_at(centre);
    harness.run();
    harness.get_by_label("Decay + Sustain").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Map Sustain to macro").is_some());
    harness.get_by_label("Unmap Decay from Macro 2").click();
    harness.run();
    let unmap: Vec<_> = harness.state().iter().filter(|a| a.id == "macro.unmap").collect();
    assert_eq!(unmap.len(), 1);
    assert_eq!(unmap[0].params["param"], "d");
}

#[test]
fn envelope_edits_and_resets_keep_the_selected_nested_device_path() {
    let panel = suhina_device_registry::panel("sampler").unwrap();
    let canvas = panel.ui.clone().unwrap();
    let mut parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    for (id, value) in [("panel_view", 1.), ("attack", 0.1), ("decay", 0.2), ("sustain", 0.6), ("release", 0.3)] {
        parameters.iter_mut().find(|p| p.id == id).unwrap().value = value;
    }
    let control = canvas.controls.iter().find(|c| c.id == "AMP_envelope").unwrap();
    let [x, y, w, h] = control.bounds;
    let plot =
        EnvelopePlot::new(Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)), [0.1, 0.2, 0.6, 0.3], 30.0, true);
    let start = plot.points[2] + Vec2::new(3.0, 1.0);
    let end = Pos2::new(plot.x(0.5) + 3.0, plot.points[2].y + 1.0);
    let first = crate::detail::detail_view::DeviceAt(vec![0, 37, 0]);
    let second = crate::detail::detail_view::DeviceAt(vec![0, 40, 0]);
    let top = crate::detail::detail_view::DeviceAt(vec![0]);
    // Two sibling Samplers with the same final index: each drag names its own full path.
    let a = pointer_gesture_at(&canvas, &parameters, &first, start, Some(end), 1);
    let edit = a.iter().find(|a| a.params["param"] == "decay").expect("the decay handle moves");
    assert_eq!(edit.params["device"], "0/37/0");
    let b = pointer_gesture_at(&canvas, &parameters, &second, start, Some(end), 1);
    let edit = b.iter().find(|a| a.params["param"] == "decay").expect("the decay handle moves");
    assert_eq!(edit.params["device"], "0/40/0");
    // A top-level Sampler names its integer index as before.
    let c = pointer_gesture_at(&canvas, &parameters, &top, start, Some(end), 1);
    let edit = c.iter().find(|a| a.params["param"] == "decay").expect("the decay handle moves");
    assert_eq!(edit.params["device"], 0);
    // Reset (double-click) goes to the same nested device and the default value.
    let reset = pointer_gesture_at(&canvas, &parameters, &first, start, None, 2);
    let reset = reset
        .iter()
        .find(|a| a.params["param"] == "decay" && a.params["value"].as_f64() != Some(0.2))
        .expect("double-click edits decay");
    assert_eq!(reset.params["device"], "0/37/0");
    for action in a.iter().chain(&b).filter(|a| a.params["param"] == "decay") {
        assert!(action.params["gesture"].as_str().is_some_and(|g| g.contains("0/37/0") || g.contains("0/40/0")));
    }

    for (id, value) in [
        ("filter_attack", 0.1),
        ("filter_decay", 0.2),
        ("filter_sustain", 0.6),
        ("filter_release", 0.3),
        ("pitch_attack", 0.1),
        ("pitch_decay", 0.2),
        ("pitch_env", 12.),
    ] {
        parameters.iter_mut().find(|p| p.id == id).unwrap().value = value;
    }
    // Dispatch drag, reset and undo against a real session with two sibling Sampler pads.
    let mut session = suhina_session::Session::new(
        suhina_test_support::ProjectBuilder::new().midi_track(1, "Drums").build_without_ids(),
    );
    session.execute("device.addDrumKit", &serde_json::json!({ "track": 1 })).unwrap();
    let param = |session: &suhina_session::Session, branch: usize, id: &str| -> Option<f64> {
        session.project().channels[0].devices[0].as_group().unwrap().branches[branch].devices[0]
            .params
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.value)
    };
    let dispatch = |session: &mut suhina_session::Session, actions: &[Action]| {
        let mut gesture = None;
        for action in actions.iter().filter(|a| a.id == "device.setParam") {
            session.execute(action.id, &action.params).unwrap();
            gesture = action.params["gesture"].as_str().map(str::to_owned);
        }
        if let Some(gesture) = gesture {
            session.execute("history.endGesture", &serde_json::json!({ "gesture": gesture })).unwrap();
        }
    };
    for (control_id, param_id, stage) in
        [("AMP_envelope", "decay", 2), ("FILTER_envelope", "filter_decay", 2), ("PITCH_envelope", "pitch_decay", 2)]
    {
        let control = canvas.controls.iter().find(|c| c.id == control_id).unwrap();
        let [x, y, w, h] = control.bounds;
        let adsr = control_id != "PITCH_envelope";
        let plot = EnvelopePlot::new(
            Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)),
            [0.1, 0.2, if adsr { 0.6 } else { 0.625 }, 0.3],
            if adsr { 30. } else { 20. },
            adsr,
        );
        let start = plot.points[stage] + Vec2::new(3., 1.);
        let end = Pos2::new(plot.x(0.6) + 3., plot.points[stage].y + 1.);
        let drag = pointer_gesture_at(&canvas, &parameters, &first, start, Some(end), 1);
        dispatch(&mut session, &drag);
        let dragged = param(&session, 37, param_id);
        assert!(dragged.is_some(), "{param_id} moved on the selected sibling");
        assert_eq!(param(&session, 40, param_id), None, "the other sibling is untouched");
        let reset = pointer_gesture_at(&canvas, &parameters, &first, start, None, 2);
        dispatch(&mut session, &reset);
        let default = parameters.iter().find(|p| p.id == param_id).unwrap().default;
        assert!((param(&session, 37, param_id).unwrap() - default).abs() < 1e-9, "{param_id} reset to default");
        assert_eq!(param(&session, 40, param_id), None, "reset leaves the other sibling untouched");
        session.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(param(&session, 37, param_id), dragged, "{param_id}: one undo takes back the reset");
        session.execute("edit.undo", &serde_json::json!({})).unwrap();
        assert_eq!(param(&session, 37, param_id), None, "{param_id}: undo takes back the drag");
        assert_eq!(param(&session, 40, param_id), None);
    }
}

/// The LFO scope draws the watched ring's history, scrolling left with the newest sample at
/// the right edge and a baseline at the offset-shifted center; fast rates are decimated across
/// the graph's columns without altering the samples.
#[test]
fn the_lfo_scope_scrolls_its_history_and_marks_the_current_value_on_the_right() {
    let panel = suhina_device_registry::panel("lfo").expect("lfo panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let scope_control = canvas.controls.iter().find(|c| c.id == "lfo_scope").expect("scope control");
    let [sx, sy, sw, sh] = scope_control.bounds;
    let field = Rect::from_min_size(Pos2::new(sx, sy), Vec2::new(sw, sh)).shrink(8.0);
    let monitor = Arc::new(suhina_engine::MeterMonitor::default());
    let scope = monitor.scope();
    scope.watch(TrackId(1), suhina_engine::model::DeviceId::NONE, 0);
    let render = |offset: f64, monitor: Arc<suhina_engine::MeterMonitor>| {
        let parameters: Vec<_> = panel
            .parameters
            .iter()
            .map(|p| GraphParameter::new(p, if p.id == "offset" { offset } else { p.default }))
            .collect();
        let state = crate::detail::device_widgets::PanelState {
            device: suhina_engine::model::DeviceId::NONE,
            name: "LFO".into(),
            enabled: true,
            file: "",
            lists: None,
            mapping: None,
            modulated: &[],
            lfo_slots: &[],
            builtin: Some("lfo"),
            expanded: false,
        };
        let context = egui::Context::default();
        let mut output = context.run_ui(Default::default(), |ui| {
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::unique("lfo-scope-monitor"), Arc::clone(&monitor));
            });
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(canvas.size[0], canvas.size[1])),
                &canvas,
                &state,
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        let mut trace = Vec::new();
        let mut dots = Vec::new();
        let mut lines = Vec::new();
        fn collect(
            shape: &egui::Shape,
            field: Rect,
            trace: &mut Vec<Vec<Pos2>>,
            dots: &mut Vec<(Pos2, f32)>,
            lines: &mut Vec<Vec<Pos2>>,
        ) {
            match shape {
                egui::Shape::Path(path)
                    if path.points.len() > 8
                        && path.points.first().is_some_and(|p| p.x > field.left() && p.x <= field.right())
                        && path.points.last().is_some_and(|p| (p.x - field.right()).abs() < 0.5) =>
                {
                    trace.push(path.points.clone());
                }
                egui::Shape::LineSegment { points, .. } => lines.push(points.to_vec()),
                egui::Shape::Circle(circle) => dots.push((circle.center, circle.radius)),
                egui::Shape::Vec(shapes) => {
                    shapes.iter().for_each(|shape| collect(shape, field, trace, dots, lines));
                }
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, field, &mut trace, &mut dots, &mut lines);
        }
        (trace, dots, lines)
    };
    let wave: Vec<f32> = (0..240).map(|i| 0.5 + 0.4 * (i as f32 * 0.08).sin()).collect();
    assert!(scope.push(TrackId(1), 0, &wave));
    let (trace_a, dots_a, _) = render(0.0, Arc::clone(&monitor));
    let line = trace_a.first().expect("the LFO trace");
    assert!(line.len() > 8, "the trace spans the graph: {}", line.len());
    let right = field.right();
    let live = dots_a
        .iter()
        .find(|(center, radius)| (center.x - right).abs() < 1.0 && (*radius - 4.0).abs() < 0.01)
        .expect("the live dot at the right side");
    assert!((live.0.y - line.last().unwrap().y).abs() < 0.5, "the dot sits on the newest sample");
    // Adding samples scrolls the history left: the path changes and the newest sample stays right.
    let more: Vec<f32> = (0..60).map(|i| 0.2 + 0.01 * i as f32).collect();
    assert!(scope.push(TrackId(1), 0, &more));
    let (trace_b, dots_b, _) = render(0.0, Arc::clone(&monitor));
    let moved = trace_b.first().expect("the moved LFO trace");
    assert_ne!(line, moved, "the history scrolls as samples arrive");
    assert!(dots_b.iter().any(|(center, radius)| (center.x - right).abs() < 1.0 && (*radius - 4.0).abs() < 0.01));
    // The baseline follows the offset-shifted center: offset 0.5 is three quarters up the field.
    let (_, _, lines_b) = render(0.5, Arc::clone(&monitor));
    let expected_y = field.bottom() - 0.75 * field.height();
    assert!(
        lines_b.iter().any(|points| {
            points.len() == 2
                && (points[0].x - field.left()).abs() < 0.5
                && (points[1].x - field.right()).abs() < 0.5
                && (points[0].y - expected_y).abs() < 0.5
        }),
        "the offset baseline is drawn at {expected_y}: {lines_b:?}"
    );
    // A held (constant) output draws a flat line at the held level, without retroactive change.
    let (_, _, _) = render(0.0, Arc::clone(&monitor));
    let flat_monitor = Arc::new(suhina_engine::MeterMonitor::default());
    flat_monitor.scope().watch(TrackId(1), suhina_engine::model::DeviceId::NONE, 0);
    flat_monitor.scope().push(TrackId(1), 0, &[0.25; 240]);
    let (flat, _, _) = render(0.0, flat_monitor);
    let flat = flat.first().expect("held flat trace");
    let high = flat.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let low = flat.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    assert!(low - high < 0.2, "a held LFO flatlines its trace: {low} .. {high}");
    // A fast 20 Hz LFO at 300 Hz sampling stays finite and bounded after column decimation.
    let fast_monitor = Arc::new(suhina_engine::MeterMonitor::default());
    fast_monitor.scope().watch(TrackId(1), suhina_engine::model::DeviceId::NONE, 0);
    let fast: Vec<f32> = (0..512).map(|i| if (i as f32 / 6.0).fract() < 0.5 { 1.0 } else { 0.0 }).collect();
    fast_monitor.scope().push(TrackId(1), 0, &fast);
    let (fast_trace, fast_dots, _) = render(0.0, fast_monitor);
    let fast_line = fast_trace.first().expect("fast trace");
    assert!(fast_line.len() <= 257, "decimated to the graph's columns");
    assert!(fast_line.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    assert!(fast_dots.iter().any(|(_, radius)| (*radius - 4.0).abs() < 0.01));
}

/// The LFO scope's draw reads the updated ring on consecutive frames: new samples visibly
/// change the path and scroll the trace left, even in one reused egui context (no cached image).
#[test]
fn the_lfo_scope_repaints_updated_ring_samples_on_consecutive_frames() {
    let panel = suhina_device_registry::panel("lfo").expect("lfo panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let scope_control = canvas.controls.iter().find(|c| c.id == "lfo_scope").expect("scope control");
    let [sx, sy, sw, sh] = scope_control.bounds;
    let field = Rect::from_min_size(Pos2::new(sx, sy), Vec2::new(sw, sh)).shrink(8.0);
    let monitor = Arc::new(suhina_engine::MeterMonitor::default());
    let scope = monitor.scope();
    scope.watch(TrackId(1), suhina_engine::model::DeviceId::NONE, 0);
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "LFO".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &[],
        lfo_slots: &[],
        builtin: Some("lfo"),
        expanded: false,
    };
    let parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let context = egui::Context::default();
    let frame = || {
        let mut output = context.run_ui(Default::default(), |ui| {
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::unique("lfo-scope-monitor"), Arc::clone(&monitor));
            });
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(canvas.size[0], canvas.size[1])),
                &canvas,
                &state,
                &parameters,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        let mut trace = Vec::new();
        fn collect(shape: &egui::Shape, field: Rect, trace: &mut Vec<Vec<Pos2>>) {
            match shape {
                egui::Shape::Path(path)
                    if path.points.len() > 8
                        && path.points.first().is_some_and(|p| p.x > field.left() && p.x <= field.right())
                        && path.points.last().is_some_and(|p| (p.x - field.right()).abs() < 0.5) =>
                {
                    trace.push(path.points.clone());
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, field, trace)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, field, &mut trace);
        }
        trace
    };
    // Fill a full ring with a 2 Hz sine at the 300 Hz scope tick.
    let samples: Vec<f32> =
        (0..512).map(|i| 0.5 + 0.45 * ((i as f32 * 2.0 / 300.0) * std::f32::consts::TAU).sin()).collect();
    scope.push(TrackId(1), 0, &samples);
    let first = frame();
    let first_trace = first.first().expect("first live trace");
    // Advance the ring by one frame and draw again with the same egui context.
    let newer: Vec<f32> =
        (512..524).map(|i| 0.5 + 0.45 * ((i as f32 * 2.0 / 300.0) * std::f32::consts::TAU).sin()).collect();
    scope.push(TrackId(1), 0, &newer);
    let second = frame();
    let second_trace = second.first().expect("second live trace");
    assert_ne!(first_trace, second_trace, "the cached frame is redrawn from the updated ring");
    assert_eq!(first_trace.len(), second_trace.len());
    let before_newest = first_trace.last().expect("first newest").y;
    let after_newest = second_trace.last().expect("second newest").y;
    assert!((before_newest - after_newest).abs() > 0.01, "the newest sample moved the right edge of the trace");
    assert!(
        second_trace.iter().all(|p| p.y >= field.top() - 0.5 && p.y <= field.bottom() + 0.5),
        "drawn within the canvas"
    );
}

/// The Rate dial turns logarithmically, as its parameter does: a slight drag from the 1 Hz
/// default does not drop it to the 0.01 Hz minimum.
#[test]
fn the_lfo_rate_dial_turns_logarithmically() {
    let panel = suhina_device_registry::panel("lfo").expect("lfo panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let control = canvas.controls.iter().find(|c| c.id == "rate").expect("rate dial");
    let [x, y, w, h] = control.bounds;
    let center = Pos2::new(x + w / 2.0, y + h / 2.0);
    let actions = pointer_gesture(&canvas, &parameters, center, Some(center + Vec2::new(0.0, 8.0)));
    let changes: Vec<f64> = actions
        .iter()
        .filter(|a| a.id == "device.setParam" && a.params["param"] == "rate")
        .filter_map(|a| a.params["value"].as_f64())
        .collect();
    let start = (1.0f64.ln() - 0.01f64.ln()) / (20.0f64.ln() - 0.01f64.ln());
    let next = (start - 8.0 / 400.0).clamp(0.0, 1.0);
    let expected = (0.01f64.ln() + next * (20.0f64.ln() - 0.01f64.ln())).exp();
    assert!(
        changes.iter().any(|rate| (rate - expected).abs() < 1e-4),
        "logarithmic drag: expected {expected}, got {changes:?}"
    );
    assert!(
        changes.iter().all(|&rate| rate > 0.5),
        "a slight downward drag leaves the rate near 1 Hz, not at the minimum: {changes:?}"
    );
}

/// Map mode marks mapped controls with a distinct badge while it is armed, tells the active
/// LFO's mapping from another LFO's, and clears the badges again when Map mode exits.
#[test]
fn map_mode_marks_mapped_controls_and_clears_them_when_exited() {
    let canvas = Arc::new(DeviceUi {
        size: [120.0, 80.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "gain".into(),
            name: "Gain".into(),
            tooltip: String::new(),
            bounds: [10.0, 10.0, 60.0, 60.0],
            widget: Some(Widget::Knob { label: "Gain".into() }),
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("gain")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let parameters = [parameter("gain", false)];
    let modulated = [crate::detail::detail_view::ModulatedParamBox {
        param: "gain".into(),
        monitor_index: None,
        source: crate::detail::detail_view::DeviceAt::at(0),
        source_name: "LFO".into(),
        slot: 1,
        bipolar: true,
        min_bound: 0.0,
        max_bound: 1.0,
        effective: None,
        clamped: 0,
    }];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Utility".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("utility"),
        expanded: false,
    };
    let target = crate::detail::detail_view::DeviceAt::at(1);
    let ctx = egui::Context::default();
    let circles = |ctx: &egui::Context| -> Vec<egui::epaint::CircleShape> {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, 80.0)),
                &canvas,
                &state,
                &parameters,
                TrackId(1),
                &target,
                &mut Vec::new(),
            );
        });
        output.textures_delta.clear();
        fn collect(shape: &egui::Shape, out: &mut Vec<egui::epaint::CircleShape>) {
            match shape {
                egui::Shape::Circle(circle) => out.push(*circle),
                egui::Shape::Vec(many) => many.iter().for_each(|shape| collect(shape, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for shape in &output.shapes {
            collect(&shape.shape, &mut out);
        }
        out
    };
    let corner = Pos2::new(65.0, 15.0);
    let active_ring = |circles: &[egui::epaint::CircleShape]| {
        circles.iter().any(|circle| {
            (circle.center - corner).length() < 0.01 && (circle.radius - 4.5).abs() < 0.01 && circle.stroke.width > 1.5
        })
    };
    let other_ring = |circles: &[egui::epaint::CircleShape]| {
        circles.iter().any(|circle| {
            (circle.center - corner).length() < 0.01 && (circle.radius - 3.6).abs() < 0.01 && circle.stroke.width > 1.3
        })
    };
    let dot = |circles: &[egui::epaint::CircleShape]| {
        circles.iter().any(|circle| {
            (circle.center - corner).length() < 0.01
                && (circle.radius - 3.0).abs() < 0.01
                && circle.fill == crate::kit::theme::studio("accent")
        })
    };

    let plain = circles(&ctx);
    assert!(dot(&plain), "mapped controls keep their accent dot outside Map mode");
    assert!(!active_ring(&plain) && !other_ring(&plain));

    crate::detail::lfo_modulation::arm(
        &ctx,
        TrackId(1),
        &crate::detail::detail_view::DeviceAt::at(0),
        suhina_engine::model::DeviceId(1),
        1,
    );
    let active = circles(&ctx);
    assert!(active_ring(&active), "the active LFO's mapping gets the prominent Map-mode ring");
    assert!(!other_ring(&active));
    assert!(dot(&active), "the mapping dot stays under the active badge");

    crate::detail::lfo_modulation::arm(
        &ctx,
        TrackId(1),
        &crate::detail::detail_view::DeviceAt::at(2),
        suhina_engine::model::DeviceId(3),
        2,
    );
    let other = circles(&ctx);
    assert!(!active_ring(&other), "another LFO's mapping is not marked as the active LFO's");
    assert!(other_ring(&other), "another LFO's mapping gets the distinct hollow ring");

    crate::detail::lfo_modulation::disarm(&ctx);
    let cleared = circles(&ctx);
    assert!(!active_ring(&cleared) && !other_ring(&cleared), "leaving Map mode clears the Map-mode markers");
    assert!(dot(&cleared), "leaving Map mode returns the control to its ordinary mapping dot");
}

/// Dragging a mapped canvas knob edits the parameter base through `device.setParam` even while
/// that LFO's Map mode is armed; it never remaps the parameter.
#[test]
fn dragging_a_mapped_canvas_knob_edits_its_base_in_map_mode() {
    let canvas = Arc::new(DeviceUi {
        size: [60.0, 60.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "gain".into(),
            name: "Gain".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 40.0, 40.0],
            widget: Some(Widget::Knob { label: "Gain".into() }),
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("gain")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let modulated = [crate::detail::detail_view::ModulatedParamBox {
        param: "gain".into(),
        monitor_index: None,
        source: crate::detail::detail_view::DeviceAt::at(0),
        source_name: "LFO".into(),
        slot: 1,
        bipolar: true,
        min_bound: 0.0,
        max_bound: 1.0,
        effective: Some(0.5),
        clamped: 0,
    }];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Utility".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("utility"),
        expanded: false,
    };
    let mut parameters = [GraphParameter {
        value: 0.25,
        modulation: Some(crate::detail::detail_view::ParamModulation {
            effective: 0.5,
            delta: 0.25,
            normalized_delta: 0.25,
            clamped: 0,
        }),
        ..parameter("gain", false)
    }];
    let target = crate::detail::detail_view::DeviceAt::at(1);
    let ctx = egui::Context::default();
    crate::detail::lfo_modulation::arm(
        &ctx,
        TrackId(1),
        &crate::detail::detail_view::DeviceAt::at(0),
        suhina_engine::model::DeviceId(1),
        1,
    );
    let start = Pos2::new(20.0, 20.0);
    let end = Pos2::new(20.0, 5.0);
    let mut actions = Vec::new();
    for (pos, pressed) in [(start, None), (start, Some(true)), (end, None), (end, Some(false))] {
        let events = pressed.map_or_else(
            || vec![egui::Event::PointerMoved(pos)],
            |pressed| {
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]
            },
        );
        let frame_actions = &mut actions;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(72.0, 72.0))),
                events,
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(60.0, 60.0)),
                    &canvas,
                    &state,
                    &parameters,
                    TrackId(1),
                    &target,
                    frame_actions,
                );
            },
        );
        output.textures_delta.clear();
        if let Some(value) = actions
            .iter()
            .filter(|a| a.id == "device.setParam" && a.params["param"] == "gain")
            .filter_map(|a| a.params["value"].as_f64())
            .next_back()
        {
            parameters[0].value = value;
        }
    }
    let edits: Vec<&Action> =
        actions.iter().filter(|a| a.id == "device.setParam" && a.params["param"] == "gain").collect();
    assert!(!edits.is_empty(), "dragging the mapped knob edits its base: {actions:?}");
    assert!(
        edits.iter().any(|a| a.params["value"].as_f64().is_some_and(|v| v > 0.25)),
        "dragging up moves the base anchor up: {edits:?}"
    );
    assert!(actions.iter().all(|a| a.id != "lfo.map"), "Map mode does not remap a dragged mapped knob: {actions:?}");
}

/// Modulation indicators and drag previews keep the parameter's normalized travel on
/// logarithmic parameters instead of treating raw Hertz values as linear.
#[test]
fn modulation_indicator_and_preview_use_logarithmic_travel() {
    let panel = suhina_device_registry::panel("subtractive").expect("subtractive panel");
    let cutoff = panel.parameters.iter().find(|p| p.id == "filter_freq").expect("filter frequency parameter");
    let parameter = GraphParameter::new(cutoff, 1000.0);
    let shape = parameter.shape();
    let expected = (1000.0f64 / 20.0).ln() / (20_000.0f64 / 20.0).ln();
    assert!(
        (shape.to_normalized(1000.0) - expected).abs() < 1e-6,
        "Filter Freq is normalized logarithmically: {} vs {expected}",
        shape.to_normalized(1000.0)
    );
    let normalized_delta = shape.to_normalized(1500.0) - shape.to_normalized(1000.0);
    let modulation =
        crate::detail::detail_view::ParamModulation { effective: 1500.0, delta: 500.0, normalized_delta, clamped: 0 };
    let preview =
        crate::detail::lfo_modulation::modulation_at_base(shape, Some(modulation), 1000.0, 2000.0).expect("preview");
    assert!((preview.effective - 3000.0).abs() < 1e-6, "normalized delta scales with the base: {}", preview.effective);
    assert_eq!(preview.clamped, 0);
    let clamped_preview = crate::detail::lfo_modulation::modulation_at_base(shape, Some(modulation), 1000.0, 15000.0)
        .expect("clamped preview");
    assert!((clamped_preview.effective - 20_000.0).abs() < 1e-6);
    assert_eq!(clamped_preview.clamped, 2);
    // When the old effective value is clamped, the full normalized delta is still kept for
    // previewing a base moved away from the bound.
    let clamped =
        crate::detail::detail_view::ParamModulation { effective: 1.0, delta: 0.1, normalized_delta: 0.6, clamped: 2 };
    let linear = GraphParameter::new(&suhina_device_sdk::Parameter::new("gain", "Gain", (0.0, 1.0), 0.0), 0.9).shape();
    let moved = crate::detail::lfo_modulation::modulation_at_base(linear, Some(clamped), 0.9, 0.5).expect("preview");
    assert!((moved.effective - 1.0).abs() < 1e-6, "the full +0.6 delta still clamps at 1.0: {}", moved.effective);
    assert_eq!(moved.clamped, 2);
}

/// Dragging an envelope point while its parameter is modulated starts from the stored base
/// value, even while the graph is drawn at the live effective value.
#[test]
fn dragging_a_modulated_envelope_point_edits_from_the_base_value() {
    let panel = suhina_device_registry::panel("sampler").expect("sampler panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let mut parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    for (id, value) in [("panel_view", 1.), ("attack", 0.1), ("decay", 0.2), ("sustain", 0.6), ("release", 0.3)] {
        parameters.iter_mut().find(|p| p.id == id).unwrap().value = value;
    }
    if let Some(decay) = parameters.iter_mut().find(|p| p.id == "decay") {
        decay.modulation = Some(crate::detail::detail_view::ParamModulation {
            effective: 0.5,
            delta: 0.3,
            normalized_delta: 0.3,
            clamped: 0,
        });
    }
    let control = canvas.controls.iter().find(|c| c.id == "AMP_envelope").unwrap();
    let [x, y, w, h] = control.bounds;
    let bounds = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
    let base_plot = EnvelopePlot::new(bounds, [0.1, 0.2, 0.6, 0.3], 30.0, true);
    let live_plot = EnvelopePlot::new(bounds, [0.1, 0.5, 0.6, 0.3], 30.0, true);
    let start = live_plot.points[2];
    let end = start + Vec2::new(15.0, 0.0);
    let delta = end - start;
    let expected = base_plot.time(base_plot.points[2].x + delta.x) - 0.1;
    let stale = live_plot.time(live_plot.points[2].x + delta.x) - 0.1;
    assert!((expected - stale).abs() > 0.05, "the base and effective drag positions differ: {expected} vs {stale}");
    let actions = pointer_gesture(&canvas, &parameters, start, Some(end));
    let decay = actions
        .iter()
        .filter(|a| a.id == "device.setParam" && a.params["param"] == "decay")
        .filter_map(|a| a.params["value"].as_f64())
        .next_back()
        .expect("the decay point drag emitted an edit");
    assert!((decay - expected).abs() < 1e-4, "base drag expected {expected}, live-derived {stale}, got {decay}");
}

/// The FM Synth's operator, filter and pitch envelope graphs (their `Graphic` paths and their
/// `Handle` points) follow the engine's live effective value in real time, while base readouts
/// stay anchored.
#[test]
fn live_modulation_moves_the_fm_synth_envelope_and_pitch_graphs() {
    let panel = suhina_device_registry::panel("fm-synth").expect("fm synth panel");
    let canvas = panel.ui.clone().expect("compact canvas");
    let graph = Rect::from_min_size(Pos2::new(260.0, 44.0), Vec2::new(288.0, 120.0)).expand(1.0);
    let render = |page: f64, target: &str, base: f64, effective: Option<f64>| {
        let mut parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
        let mut set = |id: &str, value: f64| {
            if let Some(parameter) = parameters.iter_mut().find(|p| p.id == id) {
                parameter.value = value;
            }
        };
        set("panel.op", 1.0);
        set("panel.page", page);
        set("panel.filterView", 1.0);
        set("op1.envMode", 1.0);
        set(target, base);
        if let Some(effective) = effective
            && let Some(parameter) = parameters.iter_mut().find(|p| p.id == target)
        {
            parameter.modulation = Some(crate::detail::detail_view::ParamModulation {
                effective,
                delta: effective - base,
                normalized_delta: parameter.shape().to_normalized(effective) - parameter.shape().to_normalized(base),
                clamped: 0,
            });
        }
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(canvas.size[0] + 12., canvas.size[1] + 12.),
                )),
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(canvas.size[0], canvas.size[1])),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &crate::detail::detail_view::DeviceAt::at(0),
                    &mut Vec::new(),
                );
            },
        );
        output.textures_delta.clear();
        let mut paths = Vec::new();
        let mut handles = Vec::new();
        let mut texts = Vec::new();
        fn collect(
            shape: &egui::Shape,
            graph: Rect,
            paths: &mut Vec<Vec<Pos2>>,
            handles: &mut Vec<Pos2>,
            texts: &mut Vec<String>,
        ) {
            match shape {
                egui::Shape::Path(path)
                    if path.points.len() == 27 && path.points.iter().all(|p| graph.contains(*p)) =>
                {
                    paths.push(path.points.clone());
                }
                egui::Shape::Circle(circle) if graph.contains(circle.center) => handles.push(circle.center),
                egui::Shape::Text(text) => texts.push(text.galley.job.text.clone()),
                egui::Shape::Vec(many) => many.iter().for_each(|shape| collect(shape, graph, paths, handles, texts)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            collect(&shape.shape, graph, &mut paths, &mut handles, &mut texts);
        }
        assert_eq!(paths.len(), 1, "the visible envelope graph draws one path: {paths:?}");
        assert!(!handles.is_empty(), "the visible envelope graph draws its handle points");
        (paths, handles, texts)
    };
    for (page, target, name) in [
        (0.0, "op1.env.release", "operator envelope"),
        (2.0, "filterEnv.release", "filter envelope"),
        (4.0, "pitchEnv.release", "pitch envelope"),
    ] {
        let (base_paths, base_handles, base_texts) = render(page, target, 0.05, None);
        let (live_paths, live_handles, live_texts) = render(page, target, 0.05, Some(10.0));
        let (static_paths, static_handles, _) = render(page, target, 10.0, None);
        assert_ne!(base_paths, live_paths, "{name} path follows the live effective value");
        assert_ne!(base_handles, live_handles, "{name} handle points follow the live effective value");
        assert_eq!(live_paths, static_paths, "{name} draws the live value as its base value would");
        assert_eq!(live_handles, static_handles, "{name} places handles as the live base would");
        assert_eq!(base_texts, live_texts, "{name} base readouts stay anchored");
    }
}

/// Dragging a modulated handle moves its stored base by the pointer's travel from the base
/// position, rather than snapping the base to the handle's live effective position.
#[test]
fn dragging_a_modulated_handle_edits_from_the_base_value() {
    let mut canvas = one_control([400.0, 100.0], false, handle_widget(), UiGesture::Position, UiBinding::new("level"));
    let control = &mut Arc::make_mut(&mut canvas).controls[0];
    control.bounds = [0.0, 0.0, 200.0, 100.0];
    let mut level = parameter("level", false);
    level.value = 0.25;
    level.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 0.75,
        delta: 0.5,
        normalized_delta: 0.5,
        clamped: 0,
    });
    // The live handle sits at 0.75 (x 150); moving the pointer +25 px adds +0.125 to its base.
    let (grab, to) = (Pos2::new(150.0, 50.0), Pos2::new(175.0, 50.0));
    let events = vec![
        vec![egui::Event::PointerMoved(grab)],
        press(grab, true),
        vec![egui::Event::PointerMoved(to)],
        press(to, false),
    ];
    let actions = frames(&canvas, Vec2::new(400.0, 100.0), &[level], events);
    let value = last_value(&actions).expect("the handle was dragged");
    assert!((value - 0.375).abs() < 0.01, "base moves by pointer travel from 0.25, got {value}");
}

/// Graph handles (the FM Synth envelope and pitch-envelope points, and other panels' drawn
/// handles) are not LFO mapping targets; numeric dials remain mapping targets.
#[test]
fn graph_handles_are_not_mappable_but_dials_are() {
    use suhina_device_sdk::ui::Widget;
    let panel = suhina_device_registry::panel("fm-synth").expect("fm synth panel");
    let mut handles = 0usize;
    for canvas in [panel.ui.as_ref(), panel.expanded.as_ref()].into_iter().flatten() {
        for control in &canvas.controls {
            if matches!(control.widget, Some(Widget::Handle { .. })) {
                handles += 1;
                assert!(
                    !crate::detail::lfo_modulation::canvas_control_mappable(control),
                    "{:?} is a graph handle and must not be mappable",
                    control.id
                );
            }
        }
    }
    assert!(handles > 0, "the FM Synth panel has envelope graph handles");
    let lfo = suhina_device_registry::panel("lfo").expect("lfo panel");
    let dial = lfo.ui.as_ref().unwrap().controls.iter().find(|c| c.id == "depth").expect("depth dial");
    assert!(crate::detail::lfo_modulation::canvas_control_mappable(dial), "a numeric dial stays mappable");
}

/// A plain click on a mapped bordered number opens the mapping menu and still enters the
/// DragValue's click-to-type editing, so a number typed over it sets the base.
#[test]
fn a_mapped_bordered_number_click_enters_typing_mode() {
    let canvas = Arc::new(DeviceUi {
        size: [140.0, 60.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "rate".into(),
            name: "Rate".into(),
            tooltip: String::new(),
            bounds: [10.0, 10.0, 120.0, 24.0],
            widget: Some(Widget::Number {
                decimals: 2,
                format: suhina_device_sdk::ui::TextFormat::Frequency,
                color: [255; 4],
                center: false,
                bordered: true,
                prefix: String::new(),
                suffix: String::new(),
            }),
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("rate")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let spec = suhina_device_sdk::Parameter::new("rate", "Rate", (1.0, 20.0), 1.0);
    let mut parameters = [GraphParameter::new(&spec, 1.0)];
    parameters[0].modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 5.0,
        delta: 4.0,
        normalized_delta: 0.2,
        clamped: 0,
    });
    let modulated = [crate::detail::detail_view::ModulatedParamBox {
        param: "rate".into(),
        monitor_index: None,
        source: crate::detail::detail_view::DeviceAt::at(0),
        source_name: "LFO".into(),
        slot: 1,
        bipolar: true,
        min_bound: 1.0,
        max_bound: 20.0,
        effective: Some(5.0),
        clamped: 0,
    }];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Utility".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("utility"),
        expanded: false,
    };
    let at = crate::detail::detail_view::DeviceAt::at(1);
    let ctx = egui::Context::default();
    let mut actions = Vec::new();
    let mut frame = |events: Vec<egui::Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 80.0))),
                events,
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(140.0, 60.0)),
                    &canvas,
                    &state,
                    &parameters,
                    TrackId(1),
                    &at,
                    &mut actions,
                );
            },
        );
        output.textures_delta.clear();
    };
    let center = Pos2::new(70.0, 22.0);
    frame(vec![egui::Event::PointerMoved(center)]);
    frame(vec![
        egui::Event::PointerMoved(center),
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        },
    ]);
    frame(vec![egui::Event::PointerButton {
        pos: center,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    }]);
    frame(Vec::new());
    assert!(egui::Popup::is_any_open(&ctx), "the mapped click also opens the mapping menu, not only the typed field");
    let focused = ctx.memory(|m| m.focused()).expect("the mapped DragValue keeps focus to type");
    assert!(
        egui::text_edit::TextEditState::load(&ctx, focused).is_some(),
        "clicking the mapped number opens its editable text field"
    );
    frame(vec![egui::Event::Text("2.5".into())]);
    let typed = actions
        .iter()
        .filter(|a| a.id == "device.setParam" && a.params["param"] == "rate")
        .filter_map(|a| a.params["value"].as_f64())
        .next_back();
    assert_eq!(typed, Some(2.5), "typing sets the base: {actions:?}");
}

/// A plain click on a mapped custom control opens its mapping menu without keeping egui focus,
/// editor keyboard ownership or kit value-key ownership, so ArrowUp cannot edit behind the menu.
#[test]
fn a_mapped_custom_control_plain_click_releases_focus_and_value_keys() {
    let canvas = Arc::new(DeviceUi {
        size: [80.0, 80.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "gain".into(),
            name: "Gain".into(),
            tooltip: String::new(),
            bounds: [10.0, 10.0, 40.0, 40.0],
            widget: Some(Widget::Knob { label: "Gain".into() }),
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("gain")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let mut parameter = parameter("gain", false);
    parameter.value = 0.3;
    parameter.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 0.8,
        delta: 0.5,
        normalized_delta: 0.5,
        clamped: 0,
    });
    let parameters = [parameter];
    let modulated = [crate::detail::detail_view::ModulatedParamBox {
        param: "gain".into(),
        monitor_index: None,
        source: crate::detail::detail_view::DeviceAt::at(0),
        source_name: "LFO".into(),
        slot: 1,
        bipolar: true,
        min_bound: 0.0,
        max_bound: 1.0,
        effective: Some(0.8),
        clamped: 0,
    }];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Utility".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("utility"),
        expanded: true,
    };
    let target = crate::detail::detail_view::DeviceAt::at(1);
    let ctx = egui::Context::default();
    crate::detail::detail_view::open_expanded(&ctx, TrackId(1), target.clone());
    let mut actions = Vec::new();
    let frame = |events: Vec<egui::Event>, actions: &mut Vec<Action>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(96.0, 96.0))),
                events,
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                collect_editor_keyboard(ui.ctx(), true);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(80.0, 80.0)),
                    &canvas,
                    &state,
                    &parameters,
                    TrackId(1),
                    &target,
                    actions,
                );
                collect_editor_keyboard(ui.ctx(), false);
            },
        );
        output.textures_delta.clear();
    };
    let center = Pos2::new(30.0, 30.0);
    frame(vec![egui::Event::PointerMoved(center)], &mut actions);
    frame(
        vec![
            egui::Event::PointerMoved(center),
            egui::Event::PointerButton {
                pos: center,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ],
        &mut actions,
    );
    frame(
        vec![egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
        &mut actions,
    );
    frame(Vec::new(), &mut actions);
    assert!(egui::Popup::is_any_open(&ctx), "the plain click opens the mapping menu");
    assert!(ctx.memory(|m| m.focused()).is_none(), "the mapped click gives up egui focus");
    assert!(!owns_keyboard(&ctx), "the expanded editor does not keep the keyboard after a mapped click");
    assert!(!crate::kit::widgets::value_active(&ctx), "the mapped click releases value-key ownership");
    actions.clear();
    frame(
        vec![egui::Event::Key {
            key: egui::Key::ArrowUp,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
        &mut actions,
    );
    assert!(actions.iter().all(|a| a.id != "device.setParam"), "ArrowUp must not edit behind the menu: {actions:?}");
}

/// A mapped cycling-envelope drag starts from the stored base anchor and moves by pointer travel
/// rather than snapping the base to the live effective point that was pressed.
#[test]
fn dragging_a_modulated_cycling_scope_edits_from_the_base_anchor() {
    let mut tilt = GraphParameter::new(&suhina_device_sdk::Parameter::new("tilt", "Tilt", (0., 1.), 0.5), 0.5);
    let mut hold = GraphParameter::new(&suhina_device_sdk::Parameter::new("hold", "Hold", (0., 1.), 0.2), 0.2);
    tilt.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 0.9,
        delta: 0.4,
        normalized_delta: 0.4,
        clamped: 0,
    });
    hold.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 0.7,
        delta: 0.5,
        normalized_delta: 0.5,
        clamped: 0,
    });
    let bounds = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(140.0, 58.0));
    let (press, pointer) = (Pos2::new(100.0, 30.0), Pos2::new(120.0, 40.0));
    let (t, h) = cycling_values_anchored(&tilt, &hold, bounds, pointer, press, (0.5, 0.2));
    let expected_tilt = 0.5 + 20.0 / 140.0;
    let expected_hold = 0.2 - 10.0 / 58.0;
    assert!((t - expected_tilt).abs() < 1e-6, "tilt anchored to base: {t} vs {expected_tilt}");
    assert!((h - expected_hold).abs() < 1e-6, "hold anchored to base: {h} vs {expected_hold}");

    let canvas = Arc::new(DeviceUi {
        size: [160.0, 80.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "cycling".into(),
            name: "Cycling Envelope shape".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 160.0, 80.0],
            widget: Some(Widget::CyclingScope { tilt: "tilt".into(), hold: "hold".into() }),
            visible_when: None,
            gesture: UiGesture::Position,
            x: None,
            y: None,
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let parameters = [tilt, hold];
    let actions = pointer_gesture(&canvas, &parameters, Pos2::new(80.0, 40.0), Some(Pos2::new(100.0, 50.0)));
    let edited = |id: &str| {
        actions
            .iter()
            .filter(|a| a.id == "device.setParam" && a.params["param"] == id)
            .filter_map(|a| a.params["value"].as_f64())
            .next_back()
    };
    let tilt_base = edited("tilt").expect("tilt edit");
    let hold_base = edited("hold").expect("hold edit");
    assert!((tilt_base - (0.5 + 20.0 / 160.0)).abs() < 1e-6, "tilt base anchor: {tilt_base}");
    assert!((hold_base - (0.2 - 10.0 / 80.0)).abs() < 1e-6, "hold base anchor: {hold_base}");
}
/// After a mapped cycling-envelope drag is released, a plain click reads the current base as
/// its anchor instead of the previous drag's stale start, so it writes no stale base value.
#[test]
fn a_mapped_cycling_scope_click_after_a_drag_writes_no_stale_base() {
    let canvas = Arc::new(DeviceUi {
        size: [160.0, 80.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "cycling".into(),
            name: "Cycling Envelope shape".into(),
            tooltip: String::new(),
            bounds: [0.0, 0.0, 160.0, 80.0],
            widget: Some(Widget::CyclingScope { tilt: "tilt".into(), hold: "hold".into() }),
            visible_when: None,
            gesture: UiGesture::Position,
            x: None,
            y: None,
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let mut tilt = GraphParameter::new(&suhina_device_sdk::Parameter::new("tilt", "Tilt", (0.0, 1.0), 0.5), 0.5);
    let mut hold = GraphParameter::new(&suhina_device_sdk::Parameter::new("hold", "Hold", (0.0, 1.0), 0.5), 0.5);
    for parameter in [&mut tilt, &mut hold] {
        parameter.modulation = Some(crate::detail::detail_view::ParamModulation {
            effective: 0.75,
            delta: 0.25,
            normalized_delta: 0.25,
            clamped: 0,
        });
    }
    let mut parameters = vec![tilt, hold];
    let ctx = egui::Context::default();
    let mut actions: Vec<Action> = Vec::new();
    fn button(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }
    fn frame(
        ctx: &egui::Context,
        canvas: &Arc<DeviceUi>,
        parameters: &mut [GraphParameter],
        actions: &mut Vec<Action>,
        events: Vec<egui::Event>,
    ) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 80.0))),
                events,
                ..Default::default()
            },
            |ui| {
                crate::kit::theme::install(ui.ctx());
                let _frame = crate::kit::native_css::frame(ui);
                let mut frame_actions = Vec::new();
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 80.0)),
                    canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    parameters,
                    TrackId(1),
                    &crate::detail::detail_view::DeviceAt::at(0),
                    &mut frame_actions,
                );
                for action in &frame_actions {
                    if action.id == "device.setParam"
                        && let (Some(param), Some(value)) =
                            (action.params["param"].as_str(), action.params["value"].as_f64())
                        && let Some(parameter) = parameters.iter_mut().find(|parameter| parameter.id == param)
                    {
                        parameter.value = value;
                    }
                }
                actions.extend(frame_actions);
            },
        );
        output.textures_delta.clear();
    }
    let press = Pos2::new(80.0, 40.0);
    let release = Pos2::new(100.0, 50.0);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![egui::Event::PointerMoved(press)]);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![egui::Event::PointerMoved(press), button(press, true)]);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![egui::Event::PointerMoved(release)]);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![button(release, false)]);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![egui::Event::PointerMoved(release)]);
    let tilt_after_drag = parameters.iter().find(|p| p.id == "tilt").unwrap().value;
    let hold_after_drag = parameters.iter().find(|p| p.id == "hold").unwrap().value;
    assert!((tilt_after_drag - (0.5 + 20.0 / 160.0)).abs() < 1e-6, "{tilt_after_drag}");
    assert!((hold_after_drag - (0.5 - 10.0 / 80.0)).abs() < 1e-6, "{hold_after_drag}");

    let edits_before = actions.iter().filter(|a| a.id == "device.setParam").count();
    let click = Pos2::new(120.0, 60.0);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![egui::Event::PointerMoved(click)]);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![egui::Event::PointerMoved(click), button(click, true)]);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![egui::Event::PointerMoved(click), button(click, false)]);
    frame(&ctx, &canvas, &mut parameters, &mut actions, vec![egui::Event::PointerMoved(click)]);
    let later: Vec<_> = actions
        .iter()
        .filter(|a| a.id == "device.setParam")
        .skip(edits_before)
        .filter(|a| a.params["param"] == "tilt" || a.params["param"] == "hold")
        .collect();
    assert!(later.is_empty(), "a plain click after a drag writes no stale base: {later:?}");
    assert!(
        (parameters.iter().find(|p| p.id == "tilt").unwrap().value - tilt_after_drag).abs() < 1e-6
            && (parameters.iter().find(|p| p.id == "hold").unwrap().value - hold_after_drag).abs() < 1e-6,
        "the clicked base values stayed where the drag left them"
    );
}

/// A Sampler waveform marker whose parameter a macro maps: the drag sends nothing, the marker
/// has no own edit, and its right-click offers Unmap from the macro.
#[test]
fn a_mapped_sample_marker_sends_nothing_and_unmaps() {
    use crate::detail::macro_map::{MacroTargets, Mapped, publish};
    use egui_kittest::kittest::Queryable;
    let parameter =
        |id: &str, value: f64| GraphParameter::new(&suhina_device_sdk::Parameter::new(id, id, (0., 1.), 0.), value);
    let parameters =
        vec![parameter("start", 0.5), parameter("end", 0.6), parameter("mode", 0.), parameter("playback", 0.)];
    let canvas = Arc::new(DeviceUi {
        size: [200., 80.],
        controls: vec![CustomControl {
            active_when: None,
            id: "sample".into(),
            name: "Sample".into(),
            tooltip: String::new(),
            bounds: [0., 0., 200., 80.],
            widget: Some(Widget::SampleWaveform),
            gesture: UiGesture::Position,
            visible_when: None,
            x: None,
            y: None,
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let targets = MacroTargets {
        group: Some((serde_json::json!(0), "0/0".into(), (1..=8).map(|n| format!("Macro {n}")).collect())),
        mapped: vec![Mapped {
            param: "start".into(),
            group: serde_json::json!(0),
            target: "0/0".into(),
            number: 2,
            name: "Macro 2".into(),
        }],
    };
    let mut harness =
        egui_kittest::Harness::builder().allow_missing_glyphs().with_size(Vec2::new(300., 220.)).build_ui_state(
            |ui, actions: &mut Vec<Action>| {
                publish(ui.ctx(), TrackId(1), &at, &targets);
                show(
                    ui,
                    Rect::from_min_size(Pos2::ZERO, Vec2::new(200., 80.)),
                    &canvas,
                    &crate::detail::device_widgets::PanelState::none(),
                    &parameters,
                    TrackId(1),
                    &at,
                    actions,
                );
            },
            Vec::new(),
        );
    harness.run_steps(2);
    // Start is at 0.5 in the 200 px control: the waveform field is inset 6 px each side, so its
    // marker sits at x = 6 + 0.5 * 188, near the top of the field.
    let center = Pos2::new(100., 10.);
    harness.hover_at(center);
    harness.run();
    harness.drag_at(center);
    harness.run();
    harness.hover_at(center + Vec2::new(18., 0.));
    harness.run();
    harness.drop_at(center + Vec2::new(18., 0.));
    harness.run();
    assert!(
        !harness.state().iter().any(|a| a.id == "device.setParam" && a.params["param"] == "start"),
        "a mapped marker drag sends nothing: {:?}",
        harness.state()
    );
    harness.state_mut().clear();
    harness.hover_at(center);
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
        harness.run();
    }
    harness.run();
    harness.get_by_label("Unmap from Macro 2").click();
    harness.run();
    let unmap: Vec<_> = harness.state().iter().filter(|a| a.id == "macro.unmap").collect();
    assert_eq!(unmap.len(), 1, "{:?}", harness.state());
    assert_eq!(unmap[0].params["param"], "start");
}

/// The Violin puts many dials across one panel row; each caption must fit its 36 pt cell at
/// its own font size, so the host never has to shrink or clip a caption.
#[test]
fn the_violins_dial_captions_fit_without_shrinking() {
    dial_captions_fit("violin");
}

/// The four bowed-string instruments keep every toggle's name on its button in both states;
/// only the accent fill shows whether it is on.
#[test]
fn the_strings_toggles_keep_their_names_in_both_states() {
    for instrument in ["violin", "viola", "cello", "double-bass"] {
        let panel = suhina_device_registry::panel(instrument).unwrap();
        for (canvas_name, canvas) in
            [("compact", panel.ui.as_ref().unwrap()), ("expanded", panel.expanded.as_ref().unwrap())]
        {
            for on in [false, true] {
                let parameters: Vec<_> = panel
                    .parameters
                    .iter()
                    .map(|p| {
                        let value = if matches!(p.id.as_str(), "mute" | "pizzicato" | "post_on") {
                            f64::from(u8::from(on))
                        } else {
                            p.default
                        };
                        GraphParameter::new(p, value)
                    })
                    .collect();
                let size = Vec2::new(canvas.size[0], canvas.size[1]);
                let ctx = egui::Context::default();
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let _frame = crate::kit::native_css::frame(ui);
                    show(
                        ui,
                        Rect::from_min_size(Pos2::ZERO, size),
                        canvas,
                        &crate::detail::device_widgets::PanelState::none(),
                        &parameters,
                        TrackId(1),
                        &crate::detail::detail_view::DeviceAt(vec![0]),
                        &mut Vec::new(),
                    );
                });
                output.textures_delta.clear();
                for control in canvas.controls.iter().filter(|c| c.gesture == UiGesture::Toggle) {
                    let Some(Widget::Button { label, .. }) = &control.widget else {
                        panic!("{} is not a button", control.id);
                    };
                    let [x, y, w, h] = control.bounds;
                    let bounds = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
                    let visible = output.shapes.iter().any(|shape| {
                        matches!(
                            &shape.shape,
                            egui::Shape::Text(text) if text.galley.job.text == *label && bounds.contains(text.pos)
                        )
                    });
                    assert!(
                        visible,
                        "{instrument} {canvas_name} {} hides its label {label:?} while {}",
                        control.id,
                        if on { "on" } else { "off" }
                    );
                }
            }
        }
    }
}

#[test]
fn the_cellos_dial_captions_fit_without_shrinking() {
    dial_captions_fit("cello");
}

#[test]
fn the_violas_dial_captions_fit_without_shrinking() {
    dial_captions_fit("viola");
}

#[test]
fn the_double_basses_dial_captions_fit_without_shrinking() {
    dial_captions_fit("double-bass");
}

#[test]
fn the_drum_synths_dial_captions_fit_without_shrinking() {
    dial_captions_fit("drum-synth");
}

/// A drop-down bound to a parameter inside a group with macros (Drum Synth's Choke Group in a
/// Drum Kit): a left-click opens its own list, while the right-click Map to macro menu keeps
/// its popup apart, so neither menu closes or draws over the other.
#[test]
fn a_macro_mappable_menu_opens_on_left_click_and_maps_on_right_click() {
    use crate::detail::macro_map::{MacroTargets, publish};
    use egui_kittest::kittest::Queryable;
    let panel = suhina_device_registry::panel("drum-synth").unwrap();
    let mut parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    parameters.iter_mut().find(|p| p.id == "voice").unwrap().value = 2.;
    let canvas = panel.ui.clone().unwrap();
    let preview = canvas.clone();
    let params = parameters.clone();
    let size = Vec2::new(1000.0, 300.0);
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let targets = MacroTargets {
        group: Some((serde_json::json!(0), "0/0".into(), (1..=8).map(|n| format!("Macro {n}")).collect())),
        mapped: vec![],
    };
    let mut harness = egui_kittest::Harness::builder().allow_missing_glyphs().with_size(size).build_ui_state(
        |ui, actions: &mut Vec<Action>| {
            crate::kit::theme::install(ui.ctx());
            publish(ui.ctx(), TrackId(1), &at, &targets);
            show(
                ui,
                Rect::from_min_size(Pos2::new(0.0, 20.0), Vec2::new(canvas.size[0], canvas.size[1])),
                &preview,
                &crate::detail::device_widgets::PanelState::none(),
                &params,
                TrackId(1),
                &at,
                actions,
            );
        },
        Vec::new(),
    );
    harness.run_steps(2);
    harness.get_by_label("Choke Group").click();
    harness.run();
    let mut previous = None;
    for choice in ["Off", "1", "2", "3", "4"] {
        let rect = harness.get_by_label(choice).rect();
        assert!(rect.right() <= size.x && rect.bottom() <= size.y, "{choice} is listed on screen: {rect:?}");
        if let Some(previous) = previous {
            assert!(rect.top() >= previous, "{choice} is listed under the row above: {rect:?}");
        }
        previous = Some(rect.bottom());
    }
    assert!(harness.state().is_empty(), "opening the list edits nothing");
    harness.get_by_label("2").click();
    harness.run();
    let set: Vec<_> = harness.state().iter().filter(|action| action.id == "device.setParam").collect();
    assert_eq!(set.len(), 1, "{:?}", harness.state());
    assert_eq!(set[0].params["param"], "hihat_choke");
    assert_eq!(set[0].params["value"], 2.0);
    assert_eq!(set[0].params["gesture"], "hihat_choke_menu");

    // A right-click offers the group's macro mapping instead, in a popup of its own.
    harness.state_mut().clear();
    harness.get_by_label("Choke Group").click_secondary();
    harness.run();
    assert!(harness.query_by_label("Map to macro").is_some());
    assert!(harness.query_by_label("Off").is_none(), "the choices do not share the context menu's popup");
    harness.get_by_label("Map to macro").hover();
    harness.run();
    harness.get_by_label("Macro 2").click();
    harness.run();
    let map: Vec<_> = harness.state().iter().filter(|action| action.id == "macro.map").collect();
    assert_eq!(map.len(), 1, "{:?}", harness.state());
    assert_eq!(map[0].params["track"], 1);
    assert_eq!(map[0].params["device"], 0);
    assert_eq!(map[0].params["macro"], 2);
    assert_eq!(map[0].params["target"], "0/0");
    assert_eq!(map[0].params["param"], "hihat_choke");
}

fn dial_captions_fit(id: &str) {
    let panel = suhina_device_registry::panel(id).unwrap();
    let parameters: Vec<_> = panel.parameters.iter().map(|p| GraphParameter::new(p, p.default)).collect();
    let mut canvases: Vec<(&str, std::sync::Arc<DeviceUi>)> = Vec::new();
    if let Some(compact) = panel.ui.clone() {
        canvases.push(("compact", compact));
    }
    if let Some(expanded) = panel.expanded.clone() {
        canvases.push(("expanded", expanded));
    }
    for (canvas_name, canvas) in canvases {
        let preview = canvas.clone();
        let params = parameters.clone();
        let size = Vec2::new(canvas.size[0], canvas.size[1]);
        let mut harness = egui_kittest::Harness::builder().allow_missing_glyphs().with_size(size).build_ui(move |ui| {
            crate::kit::theme::install(ui.ctx());
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, size),
                &preview,
                &crate::detail::device_widgets::PanelState::none(),
                &params,
                TrackId(1),
                &crate::detail::detail_view::DeviceAt(vec![0]),
                &mut Vec::new(),
            );
        });
        harness.run();
        for control in &canvas.controls {
            if !matches!(control.widget, Some(Widget::Dial { .. })) {
                continue;
            }
            for drawing in control.drawings().iter() {
                let Draw::Text { text, size, parameter: None, position, align, .. } = drawing else {
                    continue;
                };
                let galley = harness.ctx.fonts_mut(|fonts| {
                    fonts.layout_no_wrap(text.clone(), egui::FontId::proportional(*size), Color32::WHITE)
                });
                let x = position[0].evaluate(&|_, _, _| 0.);
                let available =
                    if *align == TextAlign::Center { 2. * x.min(control.bounds[2] - x) } else { control.bounds[2] - x };
                assert!(
                    galley.size().x <= available + 0.5,
                    "{canvas_name} {} caption {text:?} is {} pt wide in {} pt",
                    control.id,
                    galley.size().x,
                    available
                );
            }
        }
    }
}

/// A widget-less authored knob (as Multiband's panel draws) still gets the host's modulation arc.
#[test]
fn a_widgetless_drawn_knob_gets_a_modulation_arc() {
    let control = CustomControl {
        active_when: None,
        id: "lowGain".into(),
        name: "Low gain".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 48.0, 70.0],
        widget: None,
        visible_when: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new("lowGain")),
        drawing: vec![Draw::Circle { center: [24.0.into(), 26.0.into()], radius: 13.0.into(), color: [3, 1, 4, 255] }],
    };
    let parameters =
        [GraphParameter::new(&suhina_device_sdk::Parameter::new("lowGain", "Low gain", (0.0, 1.0), 0.5), 0.5)];
    let values = Values::new(&parameters);
    let arc =
        modulation_arc(&control, &control.drawing, Rect::from_min_size(Pos2::ZERO, Vec2::new(48.0, 70.0)), &values)
            .expect("a drawn knob gets an arc");
    assert!((arc.center.x - 24.0).abs() < 1e-6 && (arc.center.y - 26.0).abs() < 1e-6, "{arc:?}");
}

/// A short mapped bordered number field shows its live readout outside the base value text.
#[test]
fn a_short_mapped_number_shows_the_live_readout_without_covering_the_base_value() {
    let canvas = Arc::new(DeviceUi {
        size: [160.0, 80.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "rate".into(),
            name: "Rate".into(),
            tooltip: String::new(),
            bounds: [10.0, 20.0, 120.0, 20.0],
            widget: Some(Widget::Number {
                decimals: 2,
                format: suhina_device_sdk::ui::TextFormat::Frequency,
                color: [255; 4],
                center: true,
                bordered: true,
                prefix: String::new(),
                suffix: String::new(),
            }),
            visible_when: None,
            gesture: UiGesture::Drag,
            x: None,
            y: Some(UiBinding::new("rate")),
            drawing: Vec::new(),
        }],
        ..Default::default()
    });
    let mut rate = parameter("rate", false);
    rate.name = "Rate".into();
    rate.value = 1.0;
    rate.unit = "Hz".into();
    rate.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 2.5,
        delta: 1.5,
        normalized_delta: 0.3,
        clamped: 0,
    });
    let parameters = [rate];
    let modulated = [crate::detail::detail_view::ModulatedParamBox {
        param: "rate".into(),
        monitor_index: None,
        source: crate::detail::detail_view::DeviceAt::at(0),
        source_name: "LFO".into(),
        slot: 1,
        bipolar: true,
        min_bound: 0.0,
        max_bound: 20.0,
        effective: Some(2.5),
        clamped: 0,
    }];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Sampler".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("sampler"),
        expanded: false,
    };
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let context = egui::Context::default();
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 80.0))),
            ..Default::default()
        },
        |ui| {
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(160.0, 80.0)),
                &canvas,
                &state,
                &parameters,
                TrackId(1),
                &at,
                &mut Vec::new(),
            );
        },
    );
    output.textures_delta.clear();
    let mut texts = Vec::new();
    fn collect(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                texts.push((text.galley.job.text.clone(), egui::Rect::from_min_size(text.pos, text.galley.size())))
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, texts)),
            _ => {}
        }
    }
    for shape in &output.shapes {
        collect(&shape.shape, &mut texts);
    }
    let live = texts.iter().find(|(text, _)| text.starts_with("live ")).expect("live readout");
    assert!(live.0.contains("2.5"), "{live:?}");
    let base = texts
        .iter()
        .find(|(text, rect)| {
            !text.starts_with("live ")
                && rect.intersects(Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(120.0, 20.0)))
        })
        .map(|(_, rect)| *rect)
        .expect("base value text rect");
    assert!(!live.1.intersects(base), "live {:?} overlaps base {base:?}", live.1);
}

/// Both axes of a mapped X/Y control show distinct live readouts stacked apart.
#[test]
fn both_axes_of_a_mapped_xy_control_show_distinct_live_readouts() {
    let canvas = Arc::new(DeviceUi {
        size: [140.0, 80.0],
        controls: vec![CustomControl {
            active_when: None,
            id: "xy".into(),
            name: "XY".into(),
            tooltip: String::new(),
            bounds: [10.0, 10.0, 120.0, 60.0],
            widget: None,
            visible_when: None,
            gesture: UiGesture::Drag,
            x: Some(UiBinding::new("a")),
            y: Some(UiBinding::new("b")),
            drawing: vec![Draw::Circle {
                center: [60.0.into(), 30.0.into()],
                radius: 14.0.into(),
                color: [3, 1, 4, 255],
            }],
        }],
        ..Default::default()
    });
    let mut a = parameter("a", false);
    a.name = "Cutoff".into();
    a.value = 0.5;
    a.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 0.25,
        delta: -0.25,
        normalized_delta: -0.25,
        clamped: 0,
    });
    let mut b = parameter("b", false);
    b.name = "Resonance".into();
    b.value = 0.5;
    b.modulation = Some(crate::detail::detail_view::ParamModulation {
        effective: 0.75,
        delta: 0.25,
        normalized_delta: 0.25,
        clamped: 0,
    });
    let parameters = [a, b];
    let modulated = [
        crate::detail::detail_view::ModulatedParamBox {
            param: "a".into(),
            monitor_index: None,
            source: crate::detail::detail_view::DeviceAt::at(0),
            source_name: "LFO".into(),
            slot: 1,
            bipolar: true,
            min_bound: 0.0,
            max_bound: 1.0,
            effective: Some(0.25),
            clamped: 0,
        },
        crate::detail::detail_view::ModulatedParamBox {
            param: "b".into(),
            monitor_index: None,
            source: crate::detail::detail_view::DeviceAt::at(0),
            source_name: "LFO".into(),
            slot: 2,
            bipolar: true,
            min_bound: 0.0,
            max_bound: 1.0,
            effective: Some(0.75),
            clamped: 0,
        },
    ];
    let state = crate::detail::device_widgets::PanelState {
        device: suhina_engine::model::DeviceId::NONE,
        name: "Utility".into(),
        enabled: true,
        file: "",
        lists: None,
        mapping: None,
        modulated: &modulated,
        lfo_slots: &[],
        builtin: Some("utility"),
        expanded: false,
    };
    let at = crate::detail::detail_view::DeviceAt(vec![0, 0, 0]);
    let context = egui::Context::default();
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(140.0, 80.0))),
            ..Default::default()
        },
        |ui| {
            crate::kit::theme::install(ui.ctx());
            let _frame = crate::kit::native_css::frame(ui);
            show(
                ui,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(140.0, 80.0)),
                &canvas,
                &state,
                &parameters,
                TrackId(1),
                &at,
                &mut Vec::new(),
            );
        },
    );
    output.textures_delta.clear();
    let mut texts = Vec::new();
    fn collect(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                texts.push((text.galley.job.text.clone(), egui::Rect::from_min_size(text.pos, text.galley.size())))
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, texts)),
            _ => {}
        }
    }
    for shape in &output.shapes {
        collect(&shape.shape, &mut texts);
    }
    let live: Vec<_> = texts.iter().filter(|(text, _)| text.starts_with("live ")).collect();
    assert_eq!(live.len(), 2, "both axes show their live readout: {texts:?}");
    assert!(live.iter().any(|(text, _)| text.contains("0.25")), "{live:?}");
    assert!(live.iter().any(|(text, _)| text.contains("0.75")), "{live:?}");
    assert!(!live[0].1.intersects(live[1].1), "the two readouts do not paint over each other: {live:?}");
}
