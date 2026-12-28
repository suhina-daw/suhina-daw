// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Double Bass panel: a compact performance page and an expanded editor for the Spectral engine.
//! Every control is a typed SDK widget or a theme-aware drawing.

use suhina_device_sdk::builtin::Layout;
use suhina_device_sdk::ui::{
    CustomControl, DeviceUi, Draw, TextAlign, TextFormat, UiBinding, UiExpression, UiGesture, UiValue, Widget,
};

use crate::PARAMS;

const COMPACT_WIDTH: f32 = 408.0;
const COMPACT_HEIGHT: f32 = 140.0;
const EXPANDED_WIDTH: f32 = 428.0;
const EXPANDED_HEIGHT: f32 = 204.0;

/// The instrument's layout: the compact panel and the expanded editor.
pub fn layout() -> Layout {
    Layout { ui: Some(compact()), expanded: Some(expanded()), ..Layout::default() }
}

fn hidden_parameters() -> Vec<String> {
    PARAMS.iter().map(|p| p.id.to_string()).collect()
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
        drawing: vec![],
        visible_when: None,
    });
}

fn section_title(ui: &mut DeviceUi, title: &str, bounds: [f32; 4]) {
    push(
        ui,
        format!("label_{}_{}", title, ui.controls.len()),
        title,
        bounds,
        Some(Widget::Label { label: title.into() }),
        UiGesture::Drag,
        None,
        None,
        "",
    );
}

// A toggle button keeps its name in both states; its accent fill shows when it is on.
fn toggle(ui: &mut DeviceUi, id: &str, caption: &str, bounds: [f32; 4], tooltip: &str) {
    let x = UiBinding::new(id);
    push(
        ui,
        format!("{id}_toggle"),
        caption,
        bounds,
        Some(Widget::Button { label: caption.into(), off_label: None, indicator: false }),
        UiGesture::Toggle,
        Some(x),
        None,
        tooltip,
    );
}

fn menu(ui: &mut DeviceUi, id: &str, caption: &str, bounds: [f32; 4], tooltip: &str) {
    let x = UiBinding::new(id);
    push(ui, format!("{id}_menu"), caption, bounds, Some(Widget::Menu), UiGesture::Menu, Some(x), None, tooltip);
}

fn dial(
    ui: &mut DeviceUi,
    id: &str,
    caption: &str,
    bounds: [f32; 4],
    format: TextFormat,
    decimals: usize,
    tooltip: &str,
) {
    let y = UiBinding { parameter: id.into(), logarithmic: false, drag_scale: 1.0 };
    push(
        ui,
        format!("{id}_dial"),
        caption,
        bounds,
        Some(Widget::Dial { label: caption.into(), decimals, format, image: None, readout: None }),
        UiGesture::Drag,
        None,
        Some(y),
        tooltip,
    );
}

fn dials_row(
    ui: &mut DeviceUi,
    start_x: f32,
    y: f32,
    width: f32,
    height: f32,
    items: &[(&str, &str, TextFormat, usize, &str)],
) {
    let step = width + 4.0;
    for (i, (id, caption, format, decimals, tooltip)) in items.iter().enumerate() {
        dial(ui, id, caption, [start_x + i as f32 * step, y, width, height], *format, *decimals, tooltip);
    }
}

fn graphic(ui: &mut DeviceUi, name: &str, bounds: [f32; 4], drawing: Vec<Draw>) {
    push(
        ui,
        format!("graphic_{}", ui.controls.len()),
        name,
        bounds,
        Some(Widget::Graphic { drawing }),
        UiGesture::Drag,
        None,
        None,
        name,
    );
}

/// Live expression readout (device readout 0), shown as a percentage and 0..100 bar.
fn expression_display(width: f32, height: f32) -> Vec<Draw> {
    let readout = UiValue::Expression(Box::new(UiExpression::Readout { index: 0 }));
    let clamped = UiValue::Expression(Box::new(UiExpression::Max {
        a: UiValue::from(0.0),
        b: UiValue::Expression(Box::new(UiExpression::Min { a: UiValue::from(1.0), b: readout })),
    }));
    let percent = clamped.clone() * 100.0.into();
    let bar = (width - 8.0).max(0.0);
    let bar_y = (height - 4.0).max(0.0);
    vec![
        Draw::Text {
            position: [4.0.into(), 2.0.into()],
            text: "Expression".into(),
            size: 9.0,
            color: [3, 1, 5, 255],
            parameter: None,
            decimals: 0,
            align: TextAlign::Left,
            format: TextFormat::Number,
        },
        Draw::Value {
            position: [(width - 42.0).max(0.0).into(), 2.0.into()],
            value: percent,
            prefix: String::new(),
            suffix: "%".into(),
            color: [3, 0, 3, 255],
            size: 10.0,
            decimals: 0,
            align: TextAlign::Left,
        },
        Draw::Rect { rect: [4.0.into(), bar_y.into(), bar.into(), 3.0.into()], color: [3, 1, 3, 255], radius: 1.0 },
        Draw::Rect {
            rect: [4.0.into(), bar_y.into(), (clamped * bar.into()), 3.0.into()],
            color: [3, 0, 3, 230],
            radius: 1.0,
        },
    ]
}

fn compact() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [COMPACT_WIDTH, COMPACT_HEIGHT],
        viewport_size: Some([COMPACT_WIDTH, COMPACT_HEIGHT]),
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };
    let top = 2.0;
    let dial_y = 16.0;
    let dial_h = 64.0;
    section_title(&mut ui, "BOW", [8.0, top, 108.0, 14.0]);
    dials_row(
        &mut ui,
        8.0,
        dial_y,
        36.0,
        dial_h,
        &[
            (
                "bridge_distance",
                "Point",
                TextFormat::Number,
                0,
                "Sounding point distance from the bridge in millimeters: near is sul ponticello, far is sul tasto",
            ),
            ("bow_noise", "Noise", TextFormat::Percent, 0, "Bow-hair noise during sliding"),
            ("release", "Bow Lift", TextFormat::Seconds, 2, "Bow lift and decay time after note-off"),
        ],
    );
    section_title(&mut ui, "VIBRATO", [136.0, top, 60.0, 14.0]);
    dial(
        &mut ui,
        "vibrato_depth",
        "Depth",
        [140.0, dial_y, 36.0, dial_h],
        TextFormat::Number,
        0,
        "Vibrato depth in cents",
    );
    section_title(&mut ui, "OUTPUT", [204.0, top, 110.0, 14.0]);
    dials_row(
        &mut ui,
        204.0,
        dial_y,
        36.0,
        dial_h,
        &[
            ("pan", "Pan", TextFormat::Balance, 2, "Stereo balance"),
            ("volume", "Volume", TextFormat::Decibels, 1, "Output volume in decibels"),
            ("mic_blend", "Mic", TextFormat::Percent, 0, "Near / far microphone blend"),
            ("room", "Room", TextFormat::Percent, 0, "Early-reflection room tail level"),
            ("finish", "Finish", TextFormat::Percent, 0, "Output finish tone tilt"),
        ],
    );
    let row = 86.0;
    toggle(&mut ui, "mute", "Mute", [8.0, row, 72.0, 20.0], "Practice mute: darkens and lowers the body resonance");
    toggle(
        &mut ui,
        "pizzicato",
        "Pizzicato",
        [88.0, row, 80.0, 20.0],
        "Pluck notes started while on instead of bowing them",
    );
    menu(
        &mut ui,
        "articulation",
        "Articulation",
        [176.0, row, 104.0, 20.0],
        "Recorded sustains a bow. Short Bow alternates two recorded strokes. Other choices use synthesis.",
    );
    menu(
        &mut ui,
        "harmonic",
        "Harmonic",
        [288.0, row, 96.0, 20.0],
        "Natural or artificial harmonic node state (octave, twelfth or fifteenth)",
    );
    let row = 112.0;
    menu(
        &mut ui,
        "expression_cc",
        "Expression CC",
        [8.0, row, 116.0, 20.0],
        "Continuous energy source: CC11 Expression, CC1 Mod Wheel, or Aftertouch",
    );
    toggle(
        &mut ui,
        "post_on",
        "Room / Finish",
        [132.0, row, 112.0, 20.0],
        "Enable the optional room, mic blend and finish tone stage",
    );
    graphic(&mut ui, "Expression value", [252.0, 108.0, 148.0, 26.0], expression_display(148.0, 26.0));
    ui
}

fn expanded() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [EXPANDED_WIDTH, EXPANDED_HEIGHT],
        viewport_size: Some([EXPANDED_WIDTH, EXPANDED_HEIGHT]),
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };
    let top = 4.0;
    let dial_y = 24.0;
    let dial_h = 100.0;
    section_title(&mut ui, "BOW", [8.0, top, 120.0, 14.0]);
    dials_row(
        &mut ui,
        8.0,
        dial_y,
        40.0,
        dial_h,
        &[
            (
                "bridge_distance",
                "Point",
                TextFormat::Number,
                0,
                "Sounding point distance from the bridge in millimeters: near is sul ponticello, far is sul tasto",
            ),
            ("bow_noise", "Noise", TextFormat::Percent, 0, "Bow-hair noise during sliding"),
            ("release", "Bow Lift", TextFormat::Seconds, 2, "Bow lift and decay time after note-off"),
        ],
    );
    section_title(&mut ui, "VIBRATO", [144.0, top, 56.0, 14.0]);
    dial(
        &mut ui,
        "vibrato_depth",
        "Depth",
        [148.0, dial_y, 40.0, dial_h],
        TextFormat::Number,
        0,
        "Vibrato depth in cents",
    );
    section_title(&mut ui, "OUTPUT", [204.0, top, 120.0, 14.0]);
    dials_row(
        &mut ui,
        204.0,
        dial_y,
        40.0,
        dial_h,
        &[
            ("pan", "Pan", TextFormat::Balance, 2, "Stereo balance"),
            ("volume", "Volume", TextFormat::Decibels, 1, "Output volume in decibels"),
            ("mic_blend", "Mic", TextFormat::Percent, 0, "Near / far microphone blend"),
            ("room", "Room", TextFormat::Percent, 0, "Early-reflection room tail level"),
            ("finish", "Finish", TextFormat::Percent, 0, "Output finish tone tilt"),
        ],
    );
    let row = 140.0;
    toggle(&mut ui, "mute", "Mute", [8.0, row, 72.0, 24.0], "Practice mute: darkens and lowers the body resonance");
    toggle(
        &mut ui,
        "pizzicato",
        "Pizzicato",
        [88.0, row, 84.0, 24.0],
        "Pluck notes started while on instead of bowing them",
    );
    menu(
        &mut ui,
        "articulation",
        "Articulation",
        [180.0, row, 110.0, 24.0],
        "Recorded sustains a bow. Short Bow alternates two recorded strokes. Other choices use synthesis.",
    );
    graphic(&mut ui, "Expression value", [298.0, row, 122.0, 24.0], expression_display(122.0, 24.0));
    let row = 172.0;
    menu(
        &mut ui,
        "harmonic",
        "Harmonic",
        [8.0, row, 112.0, 24.0],
        "Natural or artificial harmonic node state (octave, twelfth or fifteenth)",
    );
    menu(
        &mut ui,
        "expression_cc",
        "Expression CC",
        [128.0, row, 136.0, 24.0],
        "Continuous energy source: CC11 Expression, CC1 Mod Wheel, or Aftertouch",
    );
    toggle(
        &mut ui,
        "post_on",
        "Room / Finish",
        [272.0, row, 112.0, 24.0],
        "Enable the optional room, mic blend and finish tone stage",
    );
    ui
}
