// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
#[test]
fn the_compressor_display_takes_no_binding_and_needs_the_compressors_parameters() {
    let control = |y: Option<UiBinding>| CustomControl {
        active_when: None,
        widget: Some(Widget::CompressorDisplay),
        id: "display".into(),
        name: "Compressor display".into(),
        tooltip: String::new(),
        bounds: [0., 0., 316., 168.],
        visible_when: None,
        gesture: UiGesture::Drag,
        x: None,
        y,
        drawing: vec![],
    };
    let parameters: Vec<Parameter> = ["threshold", "ratio", "knee", "output", "mix"]
        .iter()
        .map(|id| Parameter::new(*id, *id, (0., 1.), 0.))
        .collect();
    let ui = DeviceUi { controls: vec![control(None)], ..DeviceUi::default() };
    assert!(ui.validate_within(&parameters, &crate::ui::Limits::BUILT_IN).is_ok());
    assert!(ui.validate(&parameters).is_err(), "a .sd graph cannot claim the host-drawn display");
    assert!(ui.controls[0].drawings().is_empty(), "the host draws it");
    let ui = DeviceUi { controls: vec![control(Some(UiBinding::new("threshold")))], ..DeviceUi::default() };
    assert!(
        ui.validate_within(&parameters, &crate::ui::Limits::BUILT_IN).is_err(),
        "it edits the parameters by id, not through a binding"
    );
    let ui = DeviceUi { controls: vec![control(None)], ..DeviceUi::default() };
    assert!(
        ui.validate_within(&parameters[..4], &crate::ui::Limits::BUILT_IN).is_err(),
        "without the compressor's parameters it is no compressor's display"
    );
}
#[test]
fn the_eq_curves_display_takes_no_binding_and_draws_nothing_of_its_own() {
    let control = |x: Option<UiBinding>, y: Option<UiBinding>| CustomControl {
        active_when: None,
        widget: Some(Widget::EqCurve),
        id: "curve".into(),
        name: "EQ curve".into(),
        tooltip: String::new(),
        bounds: [0., 0., 440., 168.],
        visible_when: None,
        gesture: UiGesture::Drag,
        x,
        y,
        drawing: vec![],
    };
    // The bands the built-in EQ names: a graph file without them is not the EQ's panel.
    let bands: Vec<Parameter> = ["a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8"]
        .iter()
        .flat_map(|band| {
            ["Frequency", "Gain", "Q"]
                .iter()
                .map(move |part| Parameter::new(format!("{band}{part}"), format!("{band} {part}"), (0., 1.), 0.))
        })
        .collect();
    let ui = DeviceUi { controls: vec![control(None, None)], ..DeviceUi::default() };
    assert!(
        ui.validate_within(&bands, &crate::ui::Limits::BUILT_IN).is_ok(),
        "the display finds its bands among the EQ's parameters"
    );
    assert!(ui.validate(&bands).is_err(), "a .sd graph cannot claim the host-drawn display");
    assert!(ui.controls[0].drawings().is_empty(), "the host draws it");
    let ui = DeviceUi { controls: vec![control(Some(UiBinding::new("x")), None)], ..DeviceUi::default() };
    assert!(
        ui.validate_within(&bands, &crate::ui::Limits::BUILT_IN).is_err(),
        "a binding would name one parameter where the bands are forty"
    );
    // A canvas naming fewer than the twenty-four bands is not the EQ's panel to draw.
    let ui = DeviceUi { controls: vec![control(None, None)], ..DeviceUi::default() };
    assert!(ui.validate_within(&[], &crate::ui::Limits::BUILT_IN).is_err(), "no bands, no curve");
    let short: Vec<Parameter> = bands.iter().take(bands.len() - 1).cloned().collect();
    let ui = DeviceUi { controls: vec![control(None, None)], ..DeviceUi::default() };
    assert!(
        ui.validate_within(&short, &crate::ui::Limits::BUILT_IN).is_err(),
        "one band short is still not the EQ's panel"
    );
}

#[test]
fn panels_follow_the_theme_and_tabs_validate_their_zero_based_range() {
    let parameter = Parameter::new("view", "View", (0., 2.), 0.);
    let mut ui = DeviceUi::default();
    ui.controls.push(CustomControl {
        active_when: None,
        id: "tab".into(),
        name: "Tab".into(),
        tooltip: String::new(),
        bounds: [0., 0., 100., 20.],
        widget: Some(Widget::Button { label: "LFO".into(), off_label: None, indicator: false }),
        gesture: UiGesture::Tab(2),
        x: Some(UiBinding::new("view")),
        y: None,
        drawing: vec![],
        visible_when: None,
    });
    assert!(ui.validate(std::slice::from_ref(&parameter)).is_ok());
    let decoded: DeviceUi = serde_json::from_str(&serde_json::to_string(&ui).unwrap()).unwrap();
    assert_eq!(decoded.controls[0].gesture, UiGesture::Tab(2));
    for invalid in [0, 3] {
        ui.controls[0].gesture = UiGesture::Tab(invalid);
        assert!(ui.validate(std::slice::from_ref(&parameter)).is_err());
    }
    ui.controls[0].gesture = UiGesture::Tab(1);
    let mut nonzero = parameter.clone();
    nonzero.min = 1.;
    assert!(ui.validate(&[nonzero]).is_err());
    ui.controls[0].widget = Some(Widget::Panel { label: "FILTER".into() });
    ui.controls[0].gesture = UiGesture::Drag;
    ui.controls[0].x = None;
    assert!(ui.validate(&[parameter]).is_ok());
    let palette = WidgetPalette { control: [100, 110, 120, 255], ..WidgetPalette::default() };
    let drawing = ui.controls[0].drawings_with_palette(&palette);
    assert!(matches!(&drawing[1], Draw::Rect { color, .. } if *color == palette.control));
}
#[test]
fn widgets_work_with_unrelated_parameter_names() {
    let mut amount = Parameter::new("amount", "Amount", (1., 64.), 4.);
    amount.control = crate::ParameterControl::Choice;
    amount.ui.options = (1..=64).map(|i| i.to_string()).collect();
    let spread = Parameter::new("spread", "Spread", (0.5, 9.), 2.);
    let widgets = [
        (Widget::Button { label: "Enable".into(), off_label: None, indicator: false }, UiGesture::Toggle),
        (
            Widget::Number {
                decimals: 2,
                format: TextFormat::Number,
                color: ACCENT,
                center: false,
                bordered: false,
                prefix: String::new(),
                suffix: String::new(),
            },
            UiGesture::Drag,
        ),
        (Widget::Knob { label: "Amount".into() }, UiGesture::Drag),
        (
            Widget::Dial {
                label: "Amount".into(),
                decimals: 0,
                format: TextFormat::Number,
                image: None,
                readout: None,
            },
            UiGesture::Drag,
        ),
        (Widget::Stepper { decimals: 1 }, UiGesture::Drag),
        (Widget::Disclosure { label: "Details".into() }, UiGesture::Toggle),
        (Widget::Menu, UiGesture::Menu),
        (Widget::WaveformMenu, UiGesture::Menu),
        (Widget::FilterBand { min_hz: 1., max_hz: 64. }, UiGesture::Position),
    ];
    for (widget, gesture) in widgets {
        let mut bound_amount = amount.clone();
        if matches!(widget, Widget::WaveformMenu) {
            bound_amount.min = 0.;
            bound_amount.max = 6.;
            bound_amount.ui.options.truncate(7);
        }
        let position = gesture == UiGesture::Position;
        let drag = gesture == UiGesture::Drag;
        let control = CustomControl {
            active_when: None,
            widget: Some(widget),
            id: "reused".into(),
            name: "Reused".into(),
            tooltip: String::new(),
            bounds: [0., 0., 100., 100.],
            visible_when: None,
            gesture,
            x: (!drag).then(|| UiBinding { parameter: "amount".into(), logarithmic: position, drag_scale: 1. }),
            y: if drag {
                Some(UiBinding::new("amount"))
            } else if position {
                Some(UiBinding::new("spread"))
            } else {
                None
            },
            drawing: vec![],
        };
        assert!(!control.drawings().is_empty());
        let ui = DeviceUi { controls: vec![control], ..DeviceUi::default() };
        ui.validate(&[bound_amount, spread.clone()]).unwrap();
    }
}

#[test]
fn the_device_state_widgets_bind_no_parameter_and_the_layouts_gate_them() {
    let parameter = Parameter::new("gain", "Gain", (-24., 24.), 0.);
    let control = |widget, gesture| CustomControl {
        active_when: None,
        id: "one".into(),
        name: "One".into(),
        tooltip: String::new(),
        bounds: [0., 0., 48., 22.],
        widget: Some(widget),
        gesture,
        x: None,
        y: None,
        drawing: vec![],
        visible_when: None,
    };
    for (widget, what) in [
        (Widget::DeviceSwitch, None),
        (Widget::DeviceNote, None),
        (Widget::DeviceFiles { part: FileRowPart::Pack, what: "model".into() }, None),
        (
            Widget::DeviceFiles { part: FileRowPart::NextFile, what: "cab".into() },
            Some("a part the rows place".to_owned()),
        ),
    ] {
        let ui = DeviceUi { controls: vec![control(widget.clone(), UiGesture::Drag)], ..DeviceUi::default() };
        assert!(ui.validate(std::slice::from_ref(&parameter)).is_ok(), "{what:?}");
        let decoded: DeviceUi = serde_json::from_str(&serde_json::to_string(&ui).unwrap()).unwrap();
        assert_eq!(decoded.controls[0].widget, Some(widget.clone()));
        // No drawing of its own: the host draws it from device state.
        assert!(decoded.controls[0].drawings().is_empty());
        // A binding of its own reads nothing for these widgets.
        let mut bound = control(widget, UiGesture::Drag);
        bound.x = Some(UiBinding::new("gain"));
        let bound = DeviceUi { controls: vec![bound], ..DeviceUi::default() };
        assert!(bound.validate(std::slice::from_ref(&parameter)).is_err());
    }
    // A `what` without words is refused, so a layout cannot place a row a device takes none.
    let empty = DeviceUi {
        controls: vec![control(Widget::DeviceFiles { part: FileRowPart::File, what: String::new() }, UiGesture::Drag)],
        ..DeviceUi::default()
    };
    assert!(empty.validate(std::slice::from_ref(&parameter)).is_err());
    let long = DeviceUi {
        controls: vec![control(
            Widget::DeviceFiles { part: FileRowPart::File, what: "model file".repeat(16) },
            UiGesture::Drag,
        )],
        ..DeviceUi::default()
    };
    assert!(long.validate(&[parameter]).is_err());
}

#[test]
fn widget_drawings_resolve_the_host_palette() {
    let control = CustomControl {
        active_when: None,
        widget: Some(Widget::Button { label: "Enable".into(), off_label: None, indicator: false }),
        id: "enable".into(),
        name: "Enable".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 40.0, 12.0],
        visible_when: None,
        gesture: UiGesture::Toggle,
        x: Some(UiBinding::new("enabled")),
        y: None,
        drawing: Vec::new(),
    };
    let palette = WidgetPalette {
        text: [1, 2, 3, 255],
        panel: [4, 5, 6, 255],
        control: [7, 8, 9, 255],
        border: [10, 11, 12, 255],
        accent: [13, 14, 15, 255],
        accent_text: [16, 17, 18, 255],
    };
    let draws = control.drawings_with_palette(&palette);
    assert!(matches!(&draws[0], Draw::Rect { color, .. } if *color == palette.control));
    assert!(matches!(&draws[1], Draw::Rect { color, .. } if *color == palette.accent));
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Text { color, .. } if *color == palette.text)));

    let knob = CustomControl {
        active_when: None,
        widget: Some(Widget::Knob { label: "Amount".into() }),
        id: "amount".into(),
        name: "Amount".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 40.0, 40.0],
        visible_when: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new("amount")),
        drawing: Vec::new(),
    };
    let draws = knob.drawings_with_palette(&palette);
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Circle { color, .. } if *color == palette.border)));
    assert!(draws.iter().any(|draw| matches!(draw, Draw::Line { color, .. } if *color == palette.accent)));
    assert!(!draws.iter().any(|draw| matches!(draw, Draw::Arc { .. })));

    let authored = CustomControl {
        active_when: None,
        widget: None,
        id: "authored".into(),
        name: "Authored".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 40.0, 12.0],
        visible_when: None,
        gesture: UiGesture::Toggle,
        x: Some(UiBinding::new("enabled")),
        y: None,
        drawing: vec![Draw::Rect {
            rect: [0.0.into(), 0.0.into(), 40.0.into(), 12.0.into()],
            color: [166, 163, 255, 255],
            radius: 0.0,
        }],
    };
    assert!(
        matches!(&authored.drawings_with_palette(&palette)[0], Draw::Rect { color, .. } if *color == [166, 163, 255, 255])
    );

    let number = CustomControl {
        active_when: None,
        widget: Some(Widget::Number {
            decimals: 0,
            format: TextFormat::Number,
            color: TEXT,
            center: true,
            bordered: true,
            prefix: String::new(),
            suffix: String::new(),
        }),
        id: "value".into(),
        name: "Value".into(),
        tooltip: String::new(),
        bounds: [0.0, 0.0, 40.0, 12.0],
        visible_when: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new("value")),
        drawing: Vec::new(),
    };
    let draws = number.drawings_with_palette(&palette);
    assert!(matches!(&draws[0], Draw::Rect { color, .. } if *color == palette.border));
    assert!(matches!(&draws[1], Draw::Rect { color, .. } if *color == palette.control));
}

/// A dial's readout can show a value computed from its parameter (a rate in hertz) instead of
/// the parameter's own number; the dial still turns the bound parameter, and the expression is
/// checked against the panel's parameters (#1718).
#[test]
fn a_dial_readout_shows_its_computed_value() {
    let control = |readout| CustomControl {
        active_when: None,
        widget: Some(Widget::Dial {
            label: "Rate".into(),
            decimals: 2,
            format: TextFormat::Number,
            image: None,
            readout: Some(DialReadout { value: readout, prefix: String::new(), suffix: " Hz".into() }),
        }),
        id: "rate".into(),
        name: "Rate".into(),
        tooltip: String::new(),
        bounds: [0., 0., 46., 70.],
        visible_when: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding::new("rate")),
        drawing: vec![],
    };
    let parameters = [Parameter::new("rate", "Rate", (0., 1.), 0.5)];
    let shown = control(UiValue::from(440.0));
    let drawings = shown.drawings();
    assert!(
        drawings.iter().any(|draw| matches!(draw, Draw::Value { suffix, .. } if suffix == " Hz")),
        "the readout replaces the parameter's own value: {drawings:?}"
    );
    assert!(
        !drawings.iter().any(|draw| matches!(draw, Draw::Text { parameter: Some(id), .. } if id == "rate")),
        "no second, raw value: {drawings:?}"
    );
    let ui = DeviceUi { controls: vec![shown], ..DeviceUi::default() };
    assert!(ui.validate(&parameters).is_ok());
    let missing = control(UiValue::parameter("missing", false));
    let ui = DeviceUi { controls: vec![missing], ..DeviceUi::default() };
    assert!(ui.validate(&parameters).is_err(), "a readout names a parameter the panel has");
}
