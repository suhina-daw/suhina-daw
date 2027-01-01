// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn readout(index: u8) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Readout { index }))
}

#[test]
fn readouts_read_the_hosts_values_and_refuse_an_index_past_the_last() {
    let lookup = |id: &str, _: bool, _: bool| if id == "#r3" { -4.5 } else { 0.0 };
    assert_eq!(readout(3).evaluate(&lookup), -4.5);
    assert!(readout(31).validate(&HashSet::new(), 0, &mut 32768).is_ok());
    assert!(readout(35).validate(&HashSet::new(), 0, &mut 32768).is_err());
    let min = UiValue::Expression(Box::new(UiExpression::Min { a: 2.0.into(), b: readout(3) }));
    assert_eq!(min.evaluate(&lookup), -4.5);
}

#[test]
fn a_parameter_id_cannot_take_the_name_of_a_host_value() {
    for id in ["#r0", "#expanded", "#mine"] {
        assert!(crate::validate_parameters(&[Parameter::new(id, "Name", (0., 1.), 0.)]).is_err(), "{id}");
    }
    assert!(crate::validate_parameters(&[Parameter::new("r0", "Name", (0., 1.), 0.)]).is_ok());
}

#[test]
fn graphics_need_no_binding_and_a_negative_drag_scale_is_allowed() {
    let params = [Parameter::new("slope", "Slope", (0., 2.), 1.)];
    let mut ui = DeviceUi { size: [100., 100.], ..DeviceUi::default() };
    ui.controls.push(CustomControl {
        active_when: None,
        id: "view".into(),
        name: "View".into(),
        tooltip: String::new(),
        bounds: [0., 0., 100., 50.],
        widget: Some(Widget::Graphic { drawing: vec![] }),
        gesture: UiGesture::Drag,
        x: None,
        y: None,
        drawing: vec![],
        visible_when: None,
    });
    ui.controls.push(CustomControl {
        active_when: None,
        id: "ratio".into(),
        name: "Ratio".into(),
        tooltip: String::new(),
        bounds: [0., 50., 50., 50.],
        widget: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding { drag_scale: -1.0, ..UiBinding::new("slope") }),
        drawing: vec![],
        visible_when: None,
    });
    ui.validate(&params).unwrap();
    ui.controls[1].y = Some(UiBinding { drag_scale: -0.001, ..UiBinding::new("slope") });
    assert!(ui.validate(&params).is_err(), "a scale under 0.01 either way");
}

#[test]
fn draw_expand_and_slide_gestures_need_their_bindings() {
    let params = [Parameter::new("bar", "Bar", (0., 1.), 0.), Parameter::new("page", "Page", (0., 6.), 0.)];
    let control = |id: &str, widget, gesture, x, y| CustomControl {
        active_when: None,
        id: id.into(),
        name: id.into(),
        tooltip: String::new(),
        bounds: [0., 0., 20., 20.],
        widget,
        gesture,
        x,
        y,
        drawing: vec![],
        visible_when: None,
    };
    let button = || Some(Widget::Button { label: "%".into(), off_label: None, indicator: false });
    let with = |c| DeviceUi { size: [200., 60.], controls: vec![c], ..DeviceUi::default() };
    let bar = || Some(UiBinding::new("bar"));
    let page = || Some(UiBinding::new("page"));
    with(control("slider", None, UiGesture::Slide, bar(), None)).validate(&params).unwrap();
    with(control("slider", None, UiGesture::Slide, None, bar())).validate(&params).unwrap();
    assert!(with(control("slider", None, UiGesture::Slide, page(), bar())).validate(&params).is_err());
    assert!(with(control("slider", None, UiGesture::Slide, None, None)).validate(&params).is_err());
    assert!(with(control("slider", button(), UiGesture::Slide, page(), None)).validate(&params).is_err());
    with(control("a", None, UiGesture::Draw(2), page(), bar())).validate(&params).unwrap();
    with(control("b", button(), UiGesture::Expand(6), page(), None)).validate(&params).unwrap();
    assert!(with(control("c", None, UiGesture::Draw(2), page(), None)).validate(&params).is_err());
    assert!(with(control("d", button(), UiGesture::Expand(6), None, None)).validate(&params).is_err());
    assert!(with(control("e", button(), UiGesture::Draw(2), None, bar())).validate(&params).is_err());
}

#[test]
fn local_pages_are_bounded_native_ui_state_and_not_sd_parameters() {
    let mut ui = DeviceUi { size: [200., 60.], ..DeviceUi::default() };
    ui.controls.push(CustomControl {
        active_when: None,
        id: "model".into(),
        name: "Model".into(),
        tooltip: String::new(),
        bounds: [0., 0., 100., 30.],
        widget: Some(Widget::Button { label: "Model".into(), off_label: None, indicator: false }),
        gesture: UiGesture::Set(1),
        x: Some(UiBinding::new(PAGE_ID)),
        y: None,
        drawing: vec![],
        visible_when: Some(UiValue::parameter(PAGE_ID, false)),
    });
    ui.validate_within(&[], &Limits::BUILT_IN).unwrap();
    assert!(ui.validate(&[]).is_err(), "version 6 graph bindings remain device parameters");
    let roundtrip: DeviceUi = serde_json::from_str(&serde_json::to_string(&ui).unwrap()).unwrap();
    assert_eq!(roundtrip, ui);
    for gesture in
        [UiGesture::Set(16), UiGesture::Expand(u16::MAX), UiGesture::Toggle, UiGesture::Tab(1), UiGesture::Drag]
    {
        ui.controls[0].gesture = gesture;
        assert!(ui.validate_within(&[], &Limits::BUILT_IN).is_err(), "{gesture:?}");
    }
    ui.controls[0].gesture = UiGesture::Expand(MAX_PAGE);
    ui.validate_within(&[], &Limits::BUILT_IN).unwrap();
    ui.controls[0].x.as_mut().unwrap().logarithmic = true;
    assert!(ui.validate_within(&[], &Limits::BUILT_IN).is_err());
    assert!(crate::validate_parameters(&[Parameter::new(PAGE_ID, "Page", (0., 15.), 0.)]).is_err());
}

#[test]
fn handles_bind_an_axis_or_two_and_presets_name_declared_values() {
    let params = [Parameter::new("cut", "Cut", (20., 20_000.), 1_000.), Parameter::new("res", "Res", (0., 1.), 0.)];
    let mut ui = DeviceUi { size: [200., 60.], ..DeviceUi::default() };
    ui.controls.push(CustomControl {
        active_when: None,
        id: "cut_handle".into(),
        name: "Cut".into(),
        tooltip: String::new(),
        bounds: [0., 0., 200., 60.],
        widget: Some(Widget::Handle {
            color: [255; 4],
            span: Some([0.0.into(), readout(0)]),
            offset: None,
            dot: false,
            relative: false,
            hollow: false,
        }),
        gesture: UiGesture::Position,
        x: Some(UiBinding::new("cut")),
        y: None,
        drawing: vec![],
        visible_when: Some(UiValue::parameter(EXPANDED_ID, false)),
    });
    ui.validate(&params).unwrap();
    ui.controls[0].y = Some(UiBinding::new("res"));
    ui.validate(&params).unwrap();
    ui.controls[0].y = Some(UiBinding::new("cut"));
    assert!(ui.validate(&params).is_err(), "a point moves two parameters");
    ui.controls[0].x = None;
    ui.controls[0].y = None;
    assert!(ui.validate(&params).is_err(), "a handle needs an axis");
    ui.controls[0].x = Some(UiBinding::new("cut"));
    ui.presets.push(UiPreset { name: "Bright".into(), values: [("cut".into(), 8_000.0)].into() });
    ui.validate(&params).unwrap();
    ui.presets[0].values.insert("cut".into(), 50_000.0);
    assert!(ui.validate(&params).is_err(), "a preset value outside its range");
}

#[test]
fn a_panel_that_moves_names_what_it_moves_on() {
    let params = [Parameter::new("on", "On", (0., 1.), 0.)];
    let mut ui = DeviceUi { size: [200., 60.], ..DeviceUi::default() };
    ui.animate_when = Some(UiValue::parameter("on", false));
    ui.layers.push(Draw::rect([0., 0., 10., 10.], [255; 4]));
    ui.validate(&params).unwrap();
    ui.animate_when = Some(UiValue::parameter("nothing", false));
    assert!(ui.validate(&params).is_err(), "an unknown parameter");
    ui.animate_when = Some(UiValue::parameter(TIME_ID, false));
    ui.validate(&params).unwrap();
}

#[test]
fn a_plot_reads_its_position_and_limits_its_samples() {
    let params = [Parameter::new("cut", "Cut", (20., 20_000.), 1_000.)];
    let plot = |samples: u16, y: UiValue| Draw::Plot {
        from: 0.0.into(),
        to: 100.0.into(),
        top: 0.0.into(),
        bottom: 50.0.into(),
        samples,
        y,
        color: [255; 4],
        width: 1.0,
    };
    let canvas = |draw: Draw| DeviceUi { size: [200., 60.], layers: vec![draw], ..DeviceUi::default() };
    let along = || UiValue::parameter(PLOT_X_ID, false) * UiValue::parameter("cut", true);
    canvas(plot(64, along())).validate(&params).unwrap();
    assert!(canvas(plot(1, along())).validate(&params).is_err(), "too few samples");
    assert!(canvas(plot(513, along())).validate(&params).is_err(), "too many samples");
    assert!(canvas(plot(64, UiValue::parameter("nothing", false))).validate(&params).is_err(), "an unknown parameter");
    let saved = serde_json::to_string(&plot(64, along())).unwrap();
    assert_eq!(serde_json::from_str::<Draw>(&saved).unwrap(), plot(64, along()));
}

#[test]
fn waveform_expressions_round_trip_and_validate_parameter_references() {
    let value = UiValue::Expression(Box::new(UiExpression::Wave {
        shape: UiValue::parameter("shape", false),
        cycles: 0.25.into(),
    }));
    let saved = serde_json::to_string(&value).unwrap();
    assert_eq!(serde_json::from_str::<UiValue>(&saved).unwrap(), value);
    assert_eq!(value.evaluate(&|_, _, _| 1.), 1.);
    assert!(value.validate(&HashSet::from(["shape"]), 0, &mut 32768).is_ok());
    assert!(value.validate(&HashSet::new(), 0, &mut 32768).is_err());
}

#[test]
fn waveform_preview_round_trips_and_rejects_missing_shape() {
    let mut shape = Parameter::new("shape", "Shape", (0., 5.), 0.);
    shape.ui.options = ["Sine", "Triangle", "Saw up", "Saw down", "Square", "Random"].map(String::from).to_vec();
    let params = [Parameter::new("rate", "Rate", (0.01, 20.), 1.), shape];
    let mut ui = DeviceUi { size: [200., 60.], ..DeviceUi::default() };
    ui.controls.push(CustomControl {
        active_when: None,
        id: "preview".into(),
        name: "Preview".into(),
        tooltip: String::new(),
        bounds: [0., 0., 200., 60.],
        widget: Some(Widget::WaveformPreview { shape: "shape".into() }),
        gesture: UiGesture::Position,
        x: Some(UiBinding::new("rate")),
        y: None,
        drawing: vec![],
        visible_when: None,
    });
    ui.validate(&params).unwrap();
    assert_eq!(serde_json::from_str::<DeviceUi>(&serde_json::to_string(&ui).unwrap()).unwrap(), ui);
    assert!(!ui.controls[0].drawings().is_empty());
    ui.controls[0].widget = Some(Widget::WaveformPreview { shape: "missing".into() });
    assert!(ui.validate(&params).is_err());
}

#[test]
fn envelope_widgets_round_trip_and_reject_invalid_stage_references() {
    let params = [
        Parameter::new("a", "Attack", (0., 10.), 0.),
        Parameter::new("d", "Decay", (0., 10.), 0.),
        Parameter::new("s", "Sustain", (0., 1.), 1.),
        Parameter::new("r", "Release", (0., 10.), 0.),
    ];
    let widget =
        Widget::Envelope { attack: "a".into(), decay: "d".into(), level: "s".into(), release: Some("r".into()) };
    let mut ui = DeviceUi {
        controls: vec![CustomControl {
            active_when: None,
            widget: Some(widget),
            visible_when: None,
            id: "env".into(),
            name: "Envelope".into(),
            tooltip: String::new(),
            bounds: [0., 0., 284., 40.],
            gesture: UiGesture::Position,
            x: None,
            y: None,
            drawing: vec![],
        }],
        ..DeviceUi::default()
    };
    ui.validate(&params).unwrap();
    assert_eq!(serde_json::from_str::<DeviceUi>(&serde_json::to_string(&ui).unwrap()).unwrap(), ui);
    // Log-scaled time parameters with a positive minimum are valid.
    let log_params = [
        Parameter::new("a", "Attack", (0.0005, 60.), 0.004),
        Parameter::new("d", "Decay", (0.0005, 60.), 0.35),
        Parameter::new("s", "Sustain", (0., 1.), 0.75),
        Parameter::new("r", "Release", (0.001, 60.), 0.3),
    ];
    ui.validate(&log_params).unwrap();
    for attack in ["missing", "d"] {
        if let Some(Widget::Envelope { attack: a, .. }) = &mut ui.controls[0].widget {
            *a = attack.into();
        }
        assert!(ui.validate(&params).is_err());
    }
}

#[test]
fn drag_scale_defaults_to_one_and_rejects_invalid_values() {
    let old: UiBinding = serde_json::from_str(r#"{"parameter":"amount"}"#).unwrap();
    assert_eq!(old.drag_scale, 1.);
    let mut ui = DeviceUi {
        controls: vec![CustomControl {
            active_when: None,
            widget: None,
            visible_when: None,
            id: "amount".into(),
            name: "Amount".into(),
            tooltip: String::new(),
            bounds: [0., 0., 40., 20.],
            gesture: UiGesture::Drag,
            x: Some(old),
            y: None,
            drawing: vec![],
        }],
        ..DeviceUi::default()
    };
    let parameters = [Parameter::new("amount", "Amount", (0., 1.), 0.)];
    // A negative scale drags the other way; its size has the same limits.
    for scale in [1., 2., -1., 0., -0.001, f32::NAN, f32::INFINITY, 101., -101.] {
        ui.controls[0].x.as_mut().unwrap().drag_scale = scale;
        assert_eq!(ui.validate(&parameters).is_ok(), [1., 2., -1.].contains(&scale), "{scale}");
    }
}

#[test]
fn an_inactive_rule_names_a_reason_and_reads_only_known_values() {
    let params = [Parameter::new("mode", "Mode", (0., 2.), 0.), Parameter::new("depth", "Depth", (0., 1.), 0.5)];
    let panel = |rule: ActiveWhen| DeviceUi {
        controls: vec![CustomControl { active_when: Some(rule), ..CustomControl::number("depth", [0., 0., 60., 24.]) }],
        ..DeviceUi::default()
    };
    let mode = || UiValue::parameter("mode", false);
    assert!(panel(ActiveWhen::new(mode().equals(1.0), "Mode B only")).validate(&params).is_ok());
    assert!(panel(ActiveWhen::new(mode(), "a".repeat(MAX_INACTIVE_REASON))).validate(&params).is_ok());
    assert!(panel(ActiveWhen::new(mode(), "")).validate(&params).is_err(), "it says why");
    assert!(panel(ActiveWhen::new(mode(), "  ")).validate(&params).is_err(), "it says why");
    assert!(panel(ActiveWhen::new(mode(), "a".repeat(MAX_INACTIVE_REASON + 1))).validate(&params).is_err());
    let unknown = UiValue::parameter("missing", false);
    assert!(panel(ActiveWhen::new(unknown, "Never")).validate(&params).is_err(), "unknown parameter");
    // A host value, such as whether the expanded panel is open, may decide it too.
    let expanded = UiValue::parameter(EXPANDED_ID, false);
    assert!(panel(ActiveWhen::new(expanded, "Open the editor")).validate(&params).is_ok());
}

#[test]
fn scopes_validate_parameter_references_and_bounds() {
    let mut wave = Parameter::new("wave", "Wave", (0., 6.), 4.);
    wave.control = crate::ParameterControl::Choice;
    wave.ui.options =
        ["Sine", "Triangle", "Shark Tooth", "Saturated", "Saw", "Pulse", "Rectangle"].map(String::from).to_vec();
    let mut lfo = Parameter::new("lfo", "LFO", (0., 8.), 0.);
    lfo.control = crate::ParameterControl::Choice;
    lfo.ui.options = ["Sine", "Triangle", "Saw Up", "Saw Down", "Square", "S&H", "Wander", "Linear", "Exp"]
        .map(String::from)
        .to_vec();
    let params = [
        wave,
        lfo,
        Parameter::new("shape", "Shape", (0., 1.), 0.5),
        Parameter::new("amount", "Amount", (0., 1.), 0.5),
        Parameter::new("enabled", "Enabled", (0., 1.), 1.),
        Parameter::new("tilt", "Tilt", (0., 1.), 0.5),
        Parameter::new("hold", "Hold", (0., 1.), 0.),
    ];
    let control = |widget: Widget| CustomControl {
        widget: Some(widget),
        visible_when: None,
        active_when: None,
        id: "scope".into(),
        name: "Scope".into(),
        tooltip: String::new(),
        bounds: [0., 0., 120., 40.],
        gesture: UiGesture::Position,
        x: None,
        y: None,
        drawing: vec![],
    };
    // An oscillator without its own Shape parameter is valid with the shape omitted.
    let fixed = control(Widget::OscillatorScope { wave: "wave".into(), shape: None });
    DeviceUi { controls: vec![fixed], ..DeviceUi::default() }.validate(&params).unwrap();
    for widget in [
        Widget::OscillatorScope { wave: "wave".into(), shape: Some("shape".into()) },
        Widget::ModulationScope { shape: "lfo".into(), amount: Some("amount".into()), enabled: Some("enabled".into()) },
        Widget::ModulationScope { shape: "lfo".into(), amount: None, enabled: None },
        Widget::CyclingScope { tilt: "tilt".into(), hold: "hold".into() },
    ] {
        let ui = DeviceUi { controls: vec![control(widget.clone())], ..DeviceUi::default() };
        ui.validate(&params).unwrap_or_else(|e| panic!("{widget:?}: {e}"));
        assert_eq!(serde_json::from_str::<DeviceUi>(&serde_json::to_string(&ui).unwrap()).unwrap(), ui);
    }
    for bad in [
        Widget::OscillatorScope { wave: "missing".into(), shape: Some("shape".into()) },
        Widget::OscillatorScope { wave: "wave".into(), shape: Some("missing".into()) },
        Widget::OscillatorScope { wave: "wave".into(), shape: Some("wave".into()) },
        Widget::ModulationScope { shape: "missing".into(), amount: None, enabled: None },
        Widget::ModulationScope { shape: "lfo".into(), amount: Some("missing".into()), enabled: None },
        Widget::ModulationScope { shape: "lfo".into(), amount: Some("amount".into()), enabled: Some("missing".into()) },
        Widget::ModulationScope { shape: "lfo".into(), amount: Some("amount".into()), enabled: Some("amount".into()) },
        Widget::CyclingScope { tilt: "tilt".into(), hold: "tilt".into() },
        Widget::CyclingScope { tilt: "missing".into(), hold: "hold".into() },
    ] {
        let ui = DeviceUi { controls: vec![control(bad.clone())], ..DeviceUi::default() };
        assert!(ui.validate(&params).is_err(), "{bad:?} should be refused");
    }
    let mut tiny = control(Widget::OscillatorScope { wave: "wave".into(), shape: Some("shape".into()) });
    tiny.bounds = [0., 0., 39., 40.];
    assert!(DeviceUi { controls: vec![tiny], ..DeviceUi::default() }.validate(&params).is_err());
}

#[test]
fn lfo_widgets_require_the_lfo_parameter_set_and_scope_bounds() {
    let ids = [
        "wave",
        "sync",
        "rate",
        "time",
        "depth",
        "offset",
        "phase",
        "delay",
        "attack",
        "smooth",
        "jitter",
        "hold",
        "retrigger",
    ];
    let params: Vec<_> = ids.iter().map(|id| Parameter::new(*id, *id, (0., 1.), 0.)).collect();
    let control = |widget: Widget| CustomControl {
        active_when: None,
        widget: Some(widget),
        visible_when: None,
        id: "lfo".into(),
        name: "LFO".into(),
        tooltip: String::new(),
        bounds: [0., 0., 120., 60.],
        gesture: UiGesture::Position,
        x: None,
        y: None,
        drawing: vec![],
    };
    let scope = Widget::LfoScope { wave: "wave".into(), amount: "depth".into(), offset: "offset".into() };
    for widget in [scope.clone(), Widget::LfoMappings] {
        let ui = DeviceUi { controls: vec![control(widget.clone())], ..DeviceUi::default() };
        ui.validate_within(&params, &Limits::BUILT_IN).unwrap_or_else(|e| panic!("{widget:?}: {e}"));
        assert!(ui.validate(&params).is_err(), "a .sd graph cannot claim the host-only {widget:?}");
        assert_eq!(serde_json::from_str::<DeviceUi>(&serde_json::to_string(&ui).unwrap()).unwrap(), ui);
    }
    for bad in [
        Widget::LfoScope { wave: "missing".into(), amount: "depth".into(), offset: "offset".into() },
        Widget::LfoScope { wave: "wave".into(), amount: "offset".into(), offset: "offset".into() },
    ] {
        let ui = DeviceUi { controls: vec![control(bad.clone())], ..DeviceUi::default() };
        assert!(ui.validate_within(&params, &Limits::BUILT_IN).is_err(), "{bad:?} should be refused");
    }
    let missing: Vec<_> = params.iter().filter(|p| p.id != "attack").cloned().collect();
    let mappings = DeviceUi { controls: vec![control(Widget::LfoMappings)], ..DeviceUi::default() };
    assert!(mappings.validate_within(&missing, &Limits::BUILT_IN).is_err(), "the LFO's parameter set is required");
    let mut drag = control(scope);
    drag.gesture = UiGesture::Drag;
    assert!(
        DeviceUi { controls: vec![drag], ..DeviceUi::default() }.validate_within(&params, &Limits::BUILT_IN).is_err()
    );
    let mut tiny = control(Widget::LfoMappings);
    tiny.bounds = [0., 0., 40., 20.];
    assert!(
        DeviceUi { controls: vec![tiny], ..DeviceUi::default() }.validate_within(&params, &Limits::BUILT_IN).is_ok()
    );
}

#[test]
fn filter_scope_validates_mode_cutoff_resonance_and_bounds() {
    let mut mode = Parameter::new("mode", "Mode", (0., 3.), 0.);
    mode.control = crate::ParameterControl::Choice;
    mode.ui.options = ["Low-pass", "High-pass", "Band-pass", "Notch"].map(String::from).to_vec();
    let params = [
        mode,
        Parameter::new("cutoff", "Cutoff", (20., 20_000.), 8_000.),
        Parameter::new("resonance", "Resonance", (0., 1.1), 0.12),
    ];
    let control = |widget: Widget| CustomControl {
        widget: Some(widget),
        visible_when: None,
        active_when: None,
        id: "filter_response".into(),
        name: "Filter response".into(),
        tooltip: String::new(),
        bounds: [0., 0., 120., 32.],
        gesture: UiGesture::Position,
        x: None,
        y: None,
        drawing: vec![],
    };
    let good =
        Widget::FilterScope { mode: "mode".into(), cutoff: "cutoff".into(), resonance: Some("resonance".into()) };
    let ui = DeviceUi { controls: vec![control(good.clone())], ..DeviceUi::default() };
    ui.validate(&params).unwrap();
    assert_eq!(serde_json::from_str::<DeviceUi>(&serde_json::to_string(&ui).unwrap()).unwrap(), ui);
    let no_resonance = Widget::FilterScope { mode: "mode".into(), cutoff: "cutoff".into(), resonance: None };
    DeviceUi { controls: vec![control(no_resonance)], ..DeviceUi::default() }.validate(&params).unwrap();
    for bad in [
        Widget::FilterScope { mode: "missing".into(), cutoff: "cutoff".into(), resonance: None },
        Widget::FilterScope { mode: "mode".into(), cutoff: "missing".into(), resonance: None },
        Widget::FilterScope { mode: "mode".into(), cutoff: "cutoff".into(), resonance: Some("missing".into()) },
        Widget::FilterScope { mode: "cutoff".into(), cutoff: "cutoff".into(), resonance: None },
    ] {
        let ui = DeviceUi { controls: vec![control(bad.clone())], ..DeviceUi::default() };
        assert!(ui.validate(&params).is_err(), "{bad:?} should be refused");
    }
    let mut tiny = control(good);
    tiny.bounds = [0., 0., 39., 32.];
    assert!(DeviceUi { controls: vec![tiny], ..DeviceUi::default() }.validate(&params).is_err());
}

#[test]
fn oscillator_mix_scope_validates_sources_noise_and_bounds() {
    let choice = |id: &str, options: &[&str], default: f64| {
        let mut p = Parameter::new(id, id, (0., (options.len() - 1) as f64), default);
        p.control = crate::ParameterControl::Choice;
        p.ui.options = options.iter().map(|s| (*s).to_string()).collect();
        p
    };
    let params = [
        choice("w1", &["Sine", "Triangle", "Saw"], 2.),
        choice("w2", &["Sine", "Triangle", "Saw"], 0.),
        Parameter::new("s1", "s1", (0., 1.), 0.5),
        Parameter::new("s2", "s2", (0., 1.), 0.5),
        Parameter::new("pw1", "pw1", (0., 1.), 0.5),
        Parameter::new("g1", "g1", (-70.6, 6.), -9.),
        Parameter::new("g2", "g2", (-70.6, 6.), -9.),
        Parameter::new("gn", "gn", (-70.6, 6.), -18.),
        Parameter::new("on1", "on1", (0., 1.), 1.),
        Parameter::new("on2", "on2", (0., 1.), 1.),
        Parameter::new("onn", "onn", (0., 1.), 0.),
        Parameter::new("oct1", "oct1", (-2., 3.), 0.),
        Parameter::new("oct2", "oct2", (-2., 3.), 0.),
        Parameter::new("det2", "det2", (-7., 7.), 0.07),
        Parameter::new("cents2", "cents2", (-100., 100.), 0.),
    ];
    let source = |n: &str, with_pitch: bool| crate::ui::OscillatorMixSource {
        wave: format!("w{n}"),
        shape: (n == "1").then(|| format!("s{n}")),
        pulse_width: (n == "1").then(|| "pw1".into()),
        gain: format!("g{n}"),
        enabled: Some(format!("on{n}")),
        octave: Some(format!("oct{n}")),
        octave_offset: (n == "2").then_some(-1.0),
        detune: with_pitch.then(|| format!("det{n}")),
        detune_cents: with_pitch.then(|| "cents2".into()),
    };
    let good = Widget::OscillatorMixScope {
        sources: vec![source("1", false), source("2", true)],
        noise: Some(crate::ui::NoiseMixSource { gain: "gn".into(), enabled: Some("onn".into()) }),
    };
    let control = |widget: Widget| CustomControl {
        widget: Some(widget),
        visible_when: None,
        active_when: None,
        id: "mix".into(),
        name: "Mix".into(),
        tooltip: String::new(),
        bounds: [0., 0., 120., 40.],
        gesture: UiGesture::Position,
        x: None,
        y: None,
        drawing: vec![],
    };
    let ui = DeviceUi { controls: vec![control(good.clone())], ..DeviceUi::default() };
    ui.validate(&params).unwrap();
    assert_eq!(serde_json::from_str::<DeviceUi>(&serde_json::to_string(&ui).unwrap()).unwrap(), ui);

    let bad = [
        Widget::OscillatorMixScope { sources: vec![], noise: None },
        Widget::OscillatorMixScope {
            sources: vec![crate::ui::OscillatorMixSource { wave: "missing".into(), ..source("1", false) }],
            noise: None,
        },
        Widget::OscillatorMixScope {
            sources: vec![crate::ui::OscillatorMixSource { gain: "w1".into(), ..source("1", false) }],
            noise: None,
        },
        Widget::OscillatorMixScope {
            sources: vec![crate::ui::OscillatorMixSource { octave: Some("nope".into()), ..source("1", false) }],
            noise: None,
        },
        Widget::OscillatorMixScope {
            sources: vec![crate::ui::OscillatorMixSource { detune: Some("nope".into()), ..source("1", false) }],
            noise: None,
        },
        Widget::OscillatorMixScope {
            sources: vec![crate::ui::OscillatorMixSource { pulse_width: Some("nope".into()), ..source("1", false) }],
            noise: None,
        },
        Widget::OscillatorMixScope {
            sources: vec![crate::ui::OscillatorMixSource { detune_cents: Some("nope".into()), ..source("1", false) }],
            noise: None,
        },
        Widget::OscillatorMixScope {
            sources: vec![crate::ui::OscillatorMixSource { octave_offset: Some(7.0), ..source("1", false) }],
            noise: None,
        },
        Widget::OscillatorMixScope {
            sources: vec![crate::ui::OscillatorMixSource { octave_offset: Some(f64::NAN), ..source("1", false) }],
            noise: None,
        },
        Widget::OscillatorMixScope {
            sources: vec![source("1", false)],
            noise: Some(crate::ui::NoiseMixSource { gain: "g1".into(), enabled: None }),
        },
        Widget::OscillatorMixScope {
            sources: vec![source("1", false)],
            noise: Some(crate::ui::NoiseMixSource { gain: "missing".into(), enabled: None }),
        },
    ];
    for (i, widget) in bad.into_iter().enumerate() {
        let valid = DeviceUi { controls: vec![control(widget)], ..DeviceUi::default() }.validate(&params);
        assert!(valid.is_err(), "bad case {i} should be refused");
    }
    let single = Widget::OscillatorMixScope { sources: vec![source("1", false)], noise: None };
    DeviceUi { controls: vec![control(single)], ..DeviceUi::default() }.validate(&params).unwrap();
    let mut tiny = control(good);
    tiny.bounds = [0., 0., 39., 40.];
    assert!(DeviceUi { controls: vec![tiny], ..DeviceUi::default() }.validate(&params).is_err());
}
